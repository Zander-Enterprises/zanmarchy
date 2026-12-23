//! Settles one file in conflict: by keeping one side's version, or as the owner
//! edited it. The rules are in docs/rook-git.md.

use std::ffi::OsStr;
use std::fmt;
use std::io::{self, Read};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::super::confirm::{Action, Confirmations, Dangerous, Question, State};
use super::super::index::PrivateIndex;
use super::super::lines::content;
use super::super::read::{Name, Reader, SUBMODULE, failed, hex, index_entries, odd, text};
use super::super::replace::{After, Planned, Ready};
use super::super::run::{Args, GitError};
use super::super::stage::{enter, entry, forget};
use super::super::trash::{Copied, Found, Trash, copy_then_change, look, open_plain};
use super::MergeError;
use super::abort::{put_back, swap};
use super::now::{Going, Side, Stage, going, stage};

/// How long Git's conflict markers are, unless an attribute says otherwise.
const MARKER_SIZE: usize = 7;

/// Which version of a file to keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    /// The one of the current branch.
    Ours,
    /// The one of the branch that is merged.
    Theirs,
}

impl Keep {
    /// Git's number for this side in the index.
    fn number(self) -> u8 {
        match self {
            Keep::Ours => 2,
            Keep::Theirs => 3,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Keep::Ours => "ours",
            Keep::Theirs => "theirs",
        }
    }
}

/// What the owner is asked before one side is kept.
#[derive(Clone, Debug)]
pub struct ToKeep {
    /// That side does not have the file, so it goes.
    pub goes: bool,
    pub question: Question,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Kept {
    /// The file as it was before. Empty when there was none.
    pub copies: Vec<Copied>,
}

/// Why a file that is to count as settled may not be. Only `settle` makes one,
/// and it holds only while the merge, the file and its versions are as they were
/// then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Doubt {
    pub path: Name,
    pub why: Why,
    pub ours: Side,
    pub theirs: Side,
    /// The versions in the index.
    #[serde(skip)]
    versions: String,
    /// The file on the disk.
    #[serde(skip)]
    mark: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Git's conflict markers are still in it.
    Markers,
    /// It is not there, so settling it removes it.
    Gone,
    /// It is exactly one side's version. Git leaves a binary file, and one that
    /// a side deleted, that way, so perhaps nobody looked at it yet.
    OnlyOurs,
    OnlyTheirs,
}

impl fmt::Display for Doubt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let only = |kept: &Side, other: &Side| {
            format!(
                "is exactly as on {}. The merge would leave out what {} did to it.",
                kept.shown(),
                other.shown()
            )
        };
        let why = match self.why {
            Why::Markers => "still has conflict markers in it, the lines that start with <<<<<<<, ======= or >>>>>>>. The merge would record them as part of the file.".into(),
            Why::Gone => "is not there. The merge would record it as deleted.".into(),
            Why::OnlyOurs => only(&self.ours, &self.theirs),
            Why::OnlyTheirs => only(&self.theirs, &self.ours),
        };
        write!(f, "{} {why} Mark it as settled anyway?", self.path.shown())
    }
}

/// All that keeping one side does. Making it changes nothing.
struct Plan {
    /// None when the file is not there and is not to be.
    file: Option<Planned>,
    /// The version to keep. None when that side does not have the file.
    wanted: Option<Stage>,
    /// The commit whose `.gitattributes` count. None for those on the disk.
    attributes: Option<String>,
    state: State,
}

fn action(path: &Name, side: Keep) -> Action {
    Action {
        kind: Dangerous::Discard,
        target: format!("keep {} {}", side.word(), hex(path.bytes())),
    }
}

/// The question to put before the owner. It holds while the file, its versions
/// and the merge are as they are now.
pub fn ask_to_keep(
    reader: &Reader<'_>,
    confirmations: &Confirmations,
    path: &Name,
    side: Keep,
) -> Result<ToKeep, MergeError> {
    let going = going(reader)?;
    let plan = plan(reader, &going, path, side)?;
    let (kept, other) = match side {
        Keep::Ours => (&going.ours, &going.theirs),
        Keep::Theirs => (&going.theirs, &going.ours),
    };
    let (kept, other, shown) = (kept.shown(), other.shown(), path.shown());
    let goes = plan.wanted.is_none();
    let does = if goes {
        format!("{kept} does not have this file, so it is removed.")
    } else {
        format!("The file becomes exactly as on {kept}.")
    };
    let copy = if plan.file.as_ref().is_some_and(is_there) {
        " The file as it is now goes to the Trash first."
    } else {
        ""
    };
    let description = format!(
        "Keep only the version of {kept} for {shown}? {does} What {other} did to it, and anything you edited in it since, is left out of the merge.{copy}"
    );
    let question = confirmations
        .ask(reader.path, action(path, side), plan.state, description)
        .map_err(|e| failed(format!("Rook could not make a confirmation: {e}")))?;
    Ok(ToKeep { goes, question })
}

/// Keeps one side's version of a file, only with the token of a question asked
/// before. A copy of the file goes to the Trash first.
pub fn keep(
    reader: &Reader<'_>,
    trash: &Trash,
    confirmations: &Confirmations,
    token: Option<&str>,
    path: &Name,
    side: Keep,
) -> Result<Kept, MergeError> {
    // From here to the end, no other Git can change the index, and Rook makes
    // no other change.
    let index = PrivateIndex::take(reader)?;
    let plan = plan(reader, &going(reader)?, path, side)?;
    confirmations
        .check(token, reader.path, &action(path, side), &plan.state)
        .map_err(GitError::Refused)?;

    // All that can fail comes before the first change.
    match &plan.wanted {
        Some(wanted) => enter(&index, &wanted.mode, &wanted.id, path)?,
        None => forget(&index, path)?,
    }
    let ready = plan
        .file
        .iter()
        .map(|file| Ready::make(reader, file, plan.attributes.as_deref()))
        .collect::<Result<Vec<_>, _>>()?;
    let before: Vec<(Name, Found)> = plan
        .file
        .iter()
        .filter(|file| is_there(file))
        .map(|file| (file.name.clone(), file.found.clone()))
        .collect();
    let copies = copy_then_change(index.held(), trash, reader, &before, |copies| {
        swap(reader, &ready, copies)?;
        Ok::<_, MergeError>(copies.to_vec())
    })?;
    put_back(&index, vec![path.clone()], &copies)?;
    Ok(Kept { copies })
}

fn is_there(file: &Planned) -> bool {
    file.found != Found::Nothing
}

fn plan(reader: &Reader<'_>, going: &Going, path: &Name, side: Keep) -> Result<Plan, MergeError> {
    let stages = stages(reader, going, path)?;
    let found = look(reader, path).map_err(|e| not_read(path, &e))?;
    if found == Found::Other {
        return Err(MergeError::InTheWay(vec![path.clone()]));
    }
    let attributes = attributes_for(going, path, side)?;
    let state = State::new(&[
        ("ours", &going.ours.commit),
        ("theirs", &going.theirs.commit),
        ("versions", &in_words(&stages)),
        ("file", &found.mark()),
    ]);
    let wanted = stages.into_iter().find(|s| s.number == side.number());
    let after = match &wanted {
        Some(stage) => After::Stored {
            mode: stage.mode.clone(),
            id: stage.id.clone(),
        },
        None => After::Gone,
    };
    let stays_away = found == Found::Nothing && wanted.is_none();
    let file = Planned {
        name: path.clone(),
        found,
        after,
    };
    Ok(Plan {
        file: (!stays_away).then_some(file),
        wanted,
        attributes,
        state,
    })
}

/// The same text only for the same versions.
fn in_words(stages: &[Stage]) -> String {
    let words = stages
        .iter()
        .map(|stage| format!("{} {} {}", stage.number, stage.mode, stage.id));
    words.collect::<Vec<_>>().join("\n")
}

/// The versions the index has of a file in conflict.
fn stages(reader: &Reader<'_>, going: &Going, path: &Name) -> Result<Vec<Stage>, MergeError> {
    let mut changes = going.status.changes.iter();
    let change = changes.find(|change| change.path == *path && change.conflict.is_some());
    let change = change.ok_or_else(|| MergeError::NotInConflict(path.clone()))?;
    let args = Args::new("ls-files").opt("--unmerged").opt("-z").path(path);
    let answer = reader.read(&args)?;
    let stages = index_entries(&answer, path)?
        .into_iter()
        .map(stage)
        .collect::<Result<Vec<_>, _>>()?;
    if change.submodule || stages.iter().any(|stage| stage.mode == SUBMODULE) {
        return Err(MergeError::Submodule(path.clone()));
    }
    if stages.is_empty() {
        return Err(MergeError::NotInConflict(path.clone()));
    }
    Ok(stages)
}

/// Which `.gitattributes` decide on filters and line endings for the version to
/// keep. One in conflict has markers in it, so it can't decide on anything.
fn attributes_for(going: &Going, path: &Name, side: Keep) -> Result<Option<String>, MergeError> {
    let is_one = |name: &Name| {
        let name: &Path = name.as_ref();
        name.file_name() == Some(OsStr::new(".gitattributes"))
    };
    if is_one(path) {
        let side = match side {
            Keep::Ours => &going.ours,
            Keep::Theirs => &going.theirs,
        };
        return Ok(Some(side.commit.clone()));
    }
    let mut changes = going.status.changes.iter();
    match changes.find(|change| change.conflict.is_some() && is_one(&change.path)) {
        Some(change) => Err(MergeError::AttributesFirst(change.path.clone())),
        None => Ok(None),
    }
}

/// Marks a file as settled as it is on the disk. Only the index changes. The
/// first call gives `MergeError::Doubtful` when the file may not be settled;
/// ask the owner, and pass that doubt with the second one.
pub fn settle(
    reader: &Reader<'_>,
    path: &Name,
    accepted: Option<&Doubt>,
) -> Result<(), MergeError> {
    let index = PrivateIndex::take(reader)?;
    let going = going(reader)?;
    let stages = stages(reader, &going, path)?;
    let found = look(reader, path).map_err(|e| not_read(path, &e))?;
    if found == Found::Other {
        return Err(MergeError::NotAFile(path.clone()));
    }
    let args = Args::new("update-index").opt("--add").opt("--remove");
    index.change(&args.path(path))?;

    let why = match &found {
        Found::Nothing => stages.iter().any(|s| s.number > 1).then_some(Why::Gone),
        Found::File { .. } if has_markers(reader, path, &entry(&index, path)?)? => {
            Some(Why::Markers)
        }
        _ => same_as(&entry(&index, path)?, &stages),
    };
    let doubt = why.map(|why| Doubt {
        path: path.clone(),
        why,
        ours: going.ours.clone(),
        theirs: going.theirs.clone(),
        versions: in_words(&stages),
        mark: found.mark(),
    });
    // A yes counts only for what was asked, so also not once the reason is gone.
    if accepted != doubt.as_ref() {
        return Err(match doubt {
            Some(doubt) => MergeError::Doubtful(Box::new(doubt)),
            None => MergeError::Stale,
        });
    }
    // Git read the file by itself, and nothing locks it. Only when it is the
    // same before and after was it the one that was looked at.
    if look(reader, path).map_err(|e| not_read(path, &e))? != found {
        return Err(MergeError::Stale);
    }
    Ok(index.keep()?)
}

/// Whether the file is just one side's version. When both have the same one,
/// they differ in something else, such as the name, and there is no doubt.
fn same_as((mode, id): &(String, String), stages: &[Stage]) -> Option<Why> {
    let is = |side: Keep| {
        let mut stages = stages.iter();
        stages.any(|stage| stage.number == side.number() && stage.mode == *mode && stage.id == *id)
    };
    match (is(Keep::Ours), is(Keep::Theirs)) {
        (true, false) => Some(Why::OnlyOurs),
        (false, true) => Some(Why::OnlyTheirs),
        _ => None,
    }
}

/// Looks in the file on the disk and in the version Git is about to record.
/// With `working-tree-encoding`, only the latter can be read line by line.
fn has_markers(
    reader: &Reader<'_>,
    path: &Name,
    (mode, id): &(String, String),
) -> Result<bool, MergeError> {
    let size = marker_size(reader, path)?;
    let file = open_plain(&reader.path.join(path)).map_err(|e| not_read(path, &e))?;
    let mut bytes = Vec::new();
    file.ok_or_else(|| MergeError::NotAFile(path.clone()))?
        .read_to_end(&mut bytes)
        .map_err(|e| not_read(path, &e))?;
    Ok([bytes, content(reader, mode, id)?].iter().any(|bytes| {
        bytes
            .split(|&b| b == b'\n')
            // The attribute can have changed since Git wrote them.
            .any(|line| is_marker(line, size) || is_marker(line, MARKER_SIZE))
    }))
}

/// `<<<<<<< name`, `||||||| name`, `=======` or `>>>>>>> name`. A heading that
/// is underlined with exactly as many `=` looks the same.
fn is_marker(line: &[u8], size: usize) -> bool {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let Some(&first) = line.first() else {
        return false;
    };
    if line.len() < size || line[..size].iter().any(|&b| b != first) {
        return false;
    }
    matches!(
        (first, line.get(size)),
        (b'=', None) | (b'<' | b'|' | b'>', None | Some(b' '))
    )
}

/// The `conflict-marker-size` attribute can make them longer or shorter.
fn marker_size(reader: &Reader<'_>, path: &Name) -> Result<usize, GitError> {
    let args = Args::new("check-attr")
        .opt("-z")
        .opt("conflict-marker-size")
        .path(path);
    let answer = reader.read(&args)?;
    // The name, the attribute and its value, each ended by a NUL.
    let value = answer.split(|&b| b == 0).nth(2);
    let value = text(value.ok_or_else(|| odd("check-attr"))?)?;
    let size = value.parse::<usize>().ok().filter(|&size| size > 0);
    Ok(size.unwrap_or(MARKER_SIZE))
}

fn not_read(path: &Name, e: &io::Error) -> MergeError {
    failed(format!("Rook could not read {}: {e}", path.shown())).into()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{conflict, doubt, named, stop_at_conflict};
    use super::*;

    #[test]
    fn a_yes_to_a_doubt_counts_only_for_the_same_merge_and_versions() {
        let r = conflict("merge-doubt");
        stop_at_conflict(&r);
        let asked = doubt(&r, "f");
        let changes: [fn(&mut Doubt); 4] = [
            |doubt| doubt.ours.commit.push('0'),
            |doubt| doubt.theirs.commit.push('0'),
            |doubt| doubt.versions.push('0'),
            |doubt| doubt.mark.push('0'),
        ];
        for change in changes {
            let mut other = asked.clone();
            change(&mut other);
            let refused = settle(&r.reader(), &named("f"), Some(&other));
            assert_eq!(refused, Err(MergeError::Doubtful(Box::new(asked.clone()))));
        }
        settle(&r.reader(), &named("f"), Some(&asked)).unwrap();
    }

    #[test]
    fn markers_are_found_and_text_that_only_looks_alike_is_not() {
        let marked: [&[u8]; 6] = [
            b"<<<<<<< HEAD",
            b"||||||| 1234567",
            b"=======",
            b"=======\r",
            b">>>>>>> topic",
            b">>>>>>>",
        ];
        for line in marked {
            assert!(is_marker(line, 7), "{line:?}");
        }
        let plain: [&[u8]; 7] = [
            b"",
            b"<<<<<<",
            b"<<<<<<<<",
            b"========",
            b"======= x",
            b" =======",
            b"-------",
        ];
        for line in plain {
            assert!(!is_marker(line, 7), "{line:?}");
        }
        assert!(is_marker(b"<<<<<<<<< HEAD", 9));
    }

    #[test]
    fn only_one_sides_version_leaves_a_doubt() {
        let stage = |number, id: &str| Stage {
            mode: "100644".into(),
            id: id.into(),
            number,
        };
        let now = |id: &str| ("100644".to_string(), id.to_string());
        let apart = [stage(1, "a"), stage(2, "b"), stage(3, "c")];
        assert_eq!(same_as(&now("b"), &apart), Some(Why::OnlyOurs));
        assert_eq!(same_as(&now("c"), &apart), Some(Why::OnlyTheirs));
        // The common version, and a new one.
        assert_eq!(same_as(&now("a"), &apart), None);
        assert_eq!(same_as(&now("d"), &apart), None);
        assert_eq!(same_as(&now("b"), &[stage(2, "b"), stage(3, "b")]), None);
        let program = ("100755".to_string(), "b".to_string());
        assert_eq!(same_as(&program, &apart), None);
    }
}
