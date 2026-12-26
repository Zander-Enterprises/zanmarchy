//! What a merge should have left of each file. It comes from the result that Git
//! computed, never from the disk, where an edit may already be.

use std::collections::HashMap;
use std::fs;
use std::time::Instant;

use sha2::{Digest, Sha256};

use super::super::lines::content;
use super::super::read::{LINK, Name, Reader, SUBMODULE, odd, text};
use super::super::replace::{PROGRAM, checked_out};
use super::super::run::{Args, GitError};
use super::super::switch::COMPARE_LIMIT;
use super::super::trash::Found;
use super::abort::{closed_mode, is_closed};

/// Git's mode for a folder.
pub(super) const FOLDER: &str = "040000";

/// How many files one call names.
const FILES_AT_ONCE: usize = 200;

/// What is known of a merge without a look at the working folder.
pub(super) struct Computed<'a> {
    /// The commit before it.
    pub(super) head: &'a str,
    /// The tree of files it results in, with conflict markers.
    pub(super) result: &'a str,
    /// Permissions of the plain files before it.
    pub(super) permissions: &'a [(Name, u32)],
}

/// The `Found::mark` of each file as the merge should have left it. One that
/// can't be worked out, also for lack of time, is left out: it then counts as
/// edited.
pub(super) fn marks(
    reader: &Reader<'_>,
    merge: &Computed<'_>,
    names: &[&Name],
) -> Result<Vec<(Name, String)>, GitError> {
    let before = versions(reader, merge.head, names)?;
    let after = versions(reader, merge.result, names)?;
    let permissions: HashMap<&Name, u32> = merge.permissions.iter().map(|(n, m)| (n, *m)).collect();
    let started = Instant::now();
    let mut marks = Vec::new();
    for &name in names {
        if started.elapsed() > COMPARE_LIMIT {
            break;
        }
        let version = after.get(name);
        let old = permissions.get(name).copied();
        // Git leaves a file alone that stays as it is.
        let permissions = if version == before.get(name) {
            old
        } else {
            let new = version.and_then(|(mode, _)| new_permissions(mode == PROGRAM));
            // One that was closed to others was closed again.
            new.map(|new| match old {
                Some(old) if is_closed(old) => closed_mode(old, new),
                _ => new,
            })
        };
        if let Some(found) = left(reader, merge.result, name, version, permissions) {
            marks.push((name.clone(), found.mark()));
        }
    }
    Ok(marks)
}

fn left(
    reader: &Reader<'_>,
    result: &str,
    name: &Name,
    version: Option<&(String, String)>,
    permissions: Option<u32>,
) -> Option<Found> {
    let Some((mode, id)) = version else {
        return Some(Found::Nothing);
    };
    match mode.as_str() {
        FOLDER => Some(Found::Other),
        SUBMODULE => None,
        LINK => content(reader, mode, id).ok().map(Found::Link),
        _ => {
            let mode = permissions?;
            let bytes = checked_out(reader, name, id, Some(result)).ok()?;
            let sha = Sha256::digest(&bytes).into();
            Some(Found::File { sha, mode })
        }
    }
}

/// The permissions of a file that Git makes. None when they are not known.
pub(super) fn new_permissions(is_program: bool) -> Option<u32> {
    // The call that reads the mask also changes it for a moment.
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let mask = status
        .lines()
        .find_map(|line| line.strip_prefix("Umask:"))?;
    let mask = u32::from_str_radix(mask.trim(), 8).ok()?;
    let all = if is_program { 0o777 } else { 0o666 };
    Some(all & !mask)
}

/// The mode and content id of these names in a commit or tree. One it does not
/// have is left out.
pub(super) fn versions(
    reader: &Reader<'_>,
    tree: &str,
    names: &[&Name],
) -> Result<HashMap<Name, (String, String)>, GitError> {
    let mut found = HashMap::new();
    for some in names.chunks(FILES_AT_ONCE) {
        // `-t` also lists a folder when a file in it is asked for.
        let args = Args::new("ls-tree").opt("-t").opt("-z").name(tree);
        let args = some.iter().fold(args, |args, name| args.path(name));
        let answer = reader.read(&args)?;
        for line in answer.split(|&b| b == 0).filter(|line| !line.is_empty()) {
            let tab = line.iter().position(|&b| b == b'\t');
            let (entry, name) = line.split_at(tab.ok_or_else(|| odd("ls-tree"))?);
            let entry = text(entry)?;
            let fields: Vec<&str> = entry.split(' ').collect();
            let [mode, _, id] = fields[..] else {
                return Err(odd("ls-tree"));
            };
            found.insert(Name::new(&name[1..]), (mode.into(), id.into()));
        }
    }
    Ok(found)
}
