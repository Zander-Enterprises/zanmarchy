//! Aborts a merge: every file it touched, and the index, go back to the last
//! commit. Never with `git merge --abort`, which changes files without another
//! look at them. The rules are in docs/rook-git.md.

use std::collections::HashSet;
use std::fs::{self, Permissions};
use std::io::{self, ErrorKind};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::super::index::PrivateIndex;
use super::super::read::{Name, Reader, SUBMODULE, failed, hex, list};
use super::super::replace::{
    After, OldGit, Planned, Ready, StoppedAt, attributes_change, remove_empty_folders, swap_all,
};
use super::super::run::{Args, GitError, Options, Output};
use super::super::trash::{Copied, Found, Trash, copy_then_change, look, open_plain};
use super::MergeError;
use super::left::{FOLDER, new_permissions, versions};
use super::now::{Going, going, touched};
use super::record;
use crate::confirm::{Action, Confirmations, Dangerous, Question, State};

/// What the owner is asked before a merge is aborted.
#[derive(Clone, Debug)]
pub struct ToAbort {
    /// Files whose content now goes to the Trash.
    pub copied: Vec<Name>,
    /// Files that were edited again after they were settled. The settled
    /// version is only in Git's store, and gets no copy.
    pub only_staged: Vec<Name>,
    /// None when every file is surely as the merge of Rook's left it: nothing can
    /// be lost, so `abort` needs no token.
    pub question: Option<Question>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Aborted {
    /// Every file that was put back or removed.
    pub files: Vec<Name>,
    pub copies: Vec<Copied>,
    /// Git had put changes aside when the merge began outside Rook. They are
    /// in the stash list now.
    pub stashed: bool,
}

/// All that an abort does. Making it changes nothing.
struct Plan {
    /// Files that go come first: one that comes back can need their place.
    files: Vec<Planned>,
    copied: Vec<Name>,
    only_staged: Vec<Name>,
    /// Why it asks, for the owner.
    reason: &'static str,
    asks: bool,
    state: State,
}

fn action(going: &Going) -> Action {
    Action {
        kind: Dangerous::Discard,
        target: format!("abort {}", going.theirs.commit),
    }
}

/// What an abort would do, with a question if it can lose anything.
pub fn ask_to_abort(
    reader: &Reader<'_>,
    confirmations: &Confirmations,
) -> Result<ToAbort, MergeError> {
    let going = going(reader)?;
    let plan = plan(reader, &going)?;
    let question = if plan.asks {
        let description = describe(&going, &plan);
        let asked = confirmations.ask(reader.path, action(&going), plan.state, description);
        Some(asked.map_err(|e| failed(format!("Rook could not make a confirmation: {e}")))?)
    } else {
        None
    };
    Ok(ToAbort {
        copied: plan.copied,
        only_staged: plan.only_staged,
        question,
    })
}

fn describe(going: &Going, plan: &Plan) -> String {
    let mut text = format!(
        "Abort the merge of {} into {}? {} Every file that the merge changed or that is staged goes back to the last commit.",
        going.theirs.shown(),
        going.ours.shown(),
        plan.reason
    );
    if !plan.copied.is_empty() {
        text.push_str(&format!(
            " These go to the Trash first, as they are now:\n{}",
            list(&plan.copied, false)
        ));
    }
    if !plan.only_staged.is_empty() {
        text.push_str(&format!(
            "\n\nThese were staged and then edited again. The staged versions get no copy:\n{}",
            list(&plan.only_staged, false)
        ));
    }
    text
}

/// Aborts the merge under way. `token` is that of the question, if
/// `ask_to_abort` gave one.
pub fn abort(
    reader: &Reader<'_>,
    trash: &Trash,
    confirmations: &Confirmations,
    token: Option<&str>,
) -> Result<Aborted, MergeError> {
    // From here to the end, no other Git can change the index, and Rook makes
    // no other change.
    let index = PrivateIndex::take(reader)?;
    let going = going(reader)?;
    let plan = plan(reader, &going)?;
    if plan.asks {
        confirmations
            .check(token, reader.path, &action(&going), &plan.state)
            .map_err(GitError::Refused)?;
    }

    // All that can fail comes before the first change.
    let head = &going.ours.commit;
    // Also drops the entries of files in conflict. It touches no file.
    index.change(&Args::new("read-tree").opt("--reset").opt("-i").name(head))?;
    let files: Vec<&Planned> = plan.files.iter().collect();
    let is_decided = attributes_change(reader, &files)
        .map_err(|OldGit(_)| MergeError::OldGit(reader.git.version()))?;
    let attributes = is_decided.then_some(head.as_str());
    let ready = files
        .iter()
        .map(|file| Ready::make(reader, file, attributes))
        .collect::<Result<Vec<_>, _>>()?;
    let to_copy: HashSet<&Name> = plan.copied.iter().collect();
    let before: Vec<(Name, Found)> = files
        .iter()
        .filter(|file| to_copy.contains(&file.name))
        .map(|file| (file.name.clone(), file.found.clone()))
        .collect();
    let copies = copy_then_change(index.held(), trash, reader, &before, |copies| {
        swap(reader, &ready, copies)?;
        Ok::<_, MergeError>(copies.to_vec())
    })?;
    if let Some(record) = &going.record {
        let done: HashSet<&Name> = files.iter().map(|file| &file.name).collect();
        for (name, mode) in record.permissions() {
            give_back(reader, &name, mode, done.contains(&name));
        }
    }
    let names: Vec<Name> = files.iter().map(|file| file.name.clone()).collect();
    put_back(&index, names.clone(), &copies)?;

    // Without the owner's cancel: only Git's note of the merge is left.
    let after = Reader::new(reader.git, reader.path);
    let folder = after.git_folder().map_err(MergeError::NotCleared)?;
    let stashed = folder.join("MERGE_AUTOSTASH").exists();
    let quit = Args::new("merge").opt("--quit");
    let ended = index.held().run(&quit, Options::default());
    ended.map_err(MergeError::NotCleared)?;
    record::remove(&after);
    Ok(Aborted {
        files: names,
        copies,
        stashed,
    })
}

fn plan(reader: &Reader<'_>, going: &Going) -> Result<Plan, MergeError> {
    let status = &going.status;
    if status.total > status.changes.len() {
        return Err(MergeError::TooManyToAbort);
    }
    let names = touched(status);
    if let Some(name) = reader.not_looked_at(&names.iter().collect())?.first() {
        return Err(MergeError::NotLookedAt(name.clone()));
    }
    let mut there = Vec::new();
    // Also a file that Rook knows nothing of counts as edited.
    let mut edited = HashSet::new();
    let mut is_unsure = false;
    let mut on_disk = Sha256::new();
    for name in names {
        let found = look(reader, &name)
            .map_err(|e| failed(format!("Rook could not read {}: {e}", name.shown())))?;
        let mark = found.mark();
        on_disk.update(format!("{} {mark}\n", hex(name.bytes())));
        let left = going.record.as_ref().and_then(|record| record.left(&name));
        is_unsure |= left.is_none();
        if left != Some(&mark) {
            edited.insert(name.clone());
        }
        there.push((name, found));
    }
    let files = planned(reader, &going.ours.commit, there)?;
    let copied = files
        .iter()
        .filter(|file| file.found != Found::Nothing && edited.contains(&file.name));
    let copied: Vec<Name> = copied.map(|file| file.name.clone()).collect();
    let changes = status.changes.iter();
    let only_staged = changes.filter(|c| c.staged.is_some() && c.unstaged.is_some());
    let only_staged: Vec<Name> = only_staged.map(|c| c.path.clone()).collect();
    let asks = going.record.is_none() || !edited.is_empty() || !only_staged.is_empty();
    let reason = if going.record.is_none() || is_unsure {
        "Rook can't tell which changes are yours."
    } else {
        "Files were edited since it began."
    };

    let staged = reader.read(&Args::new("ls-files").opt("--stage").opt("-z"))?;
    let state = State::new(&[
        ("ours", &going.ours.commit),
        ("theirs", &going.theirs.commit),
        ("staged", &hex(&Sha256::digest(&staged))),
        ("files", &hex(&on_disk.finalize())),
    ]);
    Ok(Plan {
        files,
        copied,
        only_staged,
        reason,
        asks,
        state,
    })
}

/// What becomes of each file: it goes back to the last commit, or goes if that
/// does not have it.
fn planned(
    reader: &Reader<'_>,
    head: &str,
    there: Vec<(Name, Found)>,
) -> Result<Vec<Planned>, MergeError> {
    let names: Vec<&Name> = there.iter().map(|(name, _)| name).collect();
    let mut old = versions(reader, head, &names)?;
    let mut going = Vec::new();
    let mut coming = Vec::new();
    for (name, found) in there {
        match old.remove(&name).filter(|(mode, _)| mode != FOLDER) {
            // A submodule's folder stays as it is.
            Some((mode, _)) if mode == SUBMODULE => {}
            Some((mode, id)) => coming.push(Planned {
                name,
                found,
                after: After::Stored { mode, id },
            }),
            // The merge's file is not there any more. A folder that has its
            // name now is the owner's.
            None if matches!(found, Found::Nothing | Found::Other) => {}
            None => going.push(Planned {
                name,
                found,
                after: After::Gone,
            }),
        }
    }

    let places: HashSet<Name> = going.iter().map(|file| file.name.clone()).collect();
    let mut in_the_way = Vec::new();
    for file in &mut coming {
        if file.found != Found::Other {
            continue;
        }
        if reader.is_taken(&file.name, &places) {
            in_the_way.push(file.name.clone());
        }
        // Its place is free once the merge's files are gone.
        file.found = Found::Nothing;
    }
    if !in_the_way.is_empty() {
        return Err(MergeError::InTheWay(in_the_way));
    }
    going.append(&mut coming);
    Ok(going)
}

/// Swaps every file, and removes the folders that this empties. `keep` uses it
/// too.
pub(super) fn swap(
    reader: &Reader<'_>,
    ready: &[Ready<'_>],
    copies: &[Copied],
) -> Result<(), MergeError> {
    let tidy = |file: &Ready<'_>| {
        if file.goes() {
            remove_empty_folders(reader, file.name());
        }
    };
    swap_all(ready, tidy).map_err(|StoppedAt { done, why }| {
        if done.is_empty() {
            return MergeError::NotChanged(why);
        }
        partly(done, copies, why)
    })
}

/// Puts the changed copy of the index in place, after the files in `done`.
pub(super) fn put_back(
    index: &PrivateIndex<'_>,
    done: Vec<Name>,
    copies: &[Copied],
) -> Result<(), MergeError> {
    index.put().map_err(|e| {
        let why = format!("The files are done, but Git still has them as they were. {e}");
        partly(done, copies, why)
    })
}

fn partly(done: Vec<Name>, copies: &[Copied], why: String) -> MergeError {
    MergeError::Partly(Box::new(super::Partly {
        done,
        copies: copies.to_vec(),
        why,
    }))
}

/// Makes a file private again that was before the merge. A failure costs only
/// that, so it does not stop the abort. A file that the abort did not write, as
/// when one side was kept, gets them only while it has those of a new file and
/// may be run just as before: others are the owner's choice.
fn give_back(reader: &Reader<'_>, name: &Name, mode: u32, is_written: bool) {
    if reader.is_blocked(name) {
        return;
    }
    // Never what a link leads to.
    let Ok(Some(file)) = open_plain(&reader.path.join(name)) else {
        return;
    };
    let Ok(meta) = file.metadata() else {
        return;
    };
    let now = meta.permissions().mode() & 0o7777;
    let is_same_kind = (now ^ mode) & 0o100 == 0;
    let is_as_new = Some(now) == new_permissions(now & 0o100 != 0);
    if is_written || (is_same_kind && is_as_new) {
        let _ = file.set_permissions(Permissions::from_mode(mode));
    }
}

/// Runs a pull, switch or merge of Git's and returns what Git wrote. Git writes a
/// changed file afresh, so those among `names` that were closed to other
/// accounts get their permissions back. What could not be closed is added to
/// Git's words.
pub(in super::super) fn keeping_closed(
    reader: &Reader<'_>,
    names: &[Name],
    change: impl FnOnce() -> Result<Output, GitError>,
) -> Result<String, GitError> {
    let mut closed = super::permissions_before(reader, names);
    closed.retain(|(name, mode)| is_closed(*mode) && !reader.is_blocked(name));
    let ran = change().map(|output| output.stderr);
    let open: Vec<&Name> = closed
        .iter()
        .filter(|(name, mode)| close_again(reader, name, *mode).is_err())
        .map(|(name, _)| name)
        .collect();
    if open.is_empty() {
        return ran;
    }
    let open = format!(
        "Rook could not close these files to other accounts again, as they were before. Look at their permissions:\n{}",
        list(&open, false)
    );
    match ran {
        Ok(written) => Ok(format!("{written}\n{open}")),
        // An error's text shows only the first line of what Git wrote, but all
        // of `output`.
        Err(why) => Err(GitError::Stopped {
            why: Box::new(why),
            output: open,
        }),
    }
}

/// All that Git wrote, or why nothing is known of it.
pub(in super::super) fn said(error: &GitError) -> String {
    match error {
        GitError::Failed { message, .. } => message.trim().to_string(),
        GitError::Stopped { why, output } => format!("{}\n{output}", said(why)),
        other => other.to_string(),
    }
}

pub(super) fn is_closed(mode: u32) -> bool {
    mode & 0o007 == 0
}

/// The permissions that a file, `before` closed and `now` written by Git, gets:
/// those it had, except that whether it can be run is Git's to say. Never more
/// reading or writing than before.
pub(super) fn closed_mode(before: u32, now: u32) -> u32 {
    if (before ^ now) & 0o100 == 0 {
        before
    } else if now & 0o100 != 0 {
        before | ((before & 0o444) >> 2)
    } else {
        before & !0o111
    }
}

/// A file that is gone, or has a link or folder in its place, is left alone.
fn close_again(reader: &Reader<'_>, name: &Name, before: u32) -> io::Result<()> {
    let path = reader.path.canonicalize()?.join(name);
    let file = match open_plain(&path) {
        Ok(Some(file)) => file,
        Ok(None) => return Ok(()),
        Err(e) if is_not_there(&e) => return Ok(()),
        Err(e) => return Err(e),
    };
    // A folder above can be a link now, which leads to another file.
    if fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))? != path {
        return Ok(());
    }
    let now = file.metadata()?.permissions().mode() & 0o7777;
    let wanted = closed_mode(before, now);
    if now == wanted {
        return Ok(());
    }
    file.set_permissions(Permissions::from_mode(wanted))
}

/// Nothing, or a link, where the file was.
fn is_not_there(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
        || e.raw_os_error() == Some(libc::ELOOP)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_permissions_come_back_and_only_the_program_bit_is_gits() {
        for (before, now, wanted) in [
            (0o600, 0o644, 0o600),
            (0o700, 0o755, 0o700),
            (0o600, 0o755, 0o700),
            (0o640, 0o755, 0o750),
            (0o700, 0o644, 0o600),
        ] {
            assert_eq!(closed_mode(before, now), wanted, "{before:o} {now:o}");
        }
        assert!(is_closed(0o600) && is_closed(0o640) && is_closed(0o770));
        assert!(!is_closed(0o644) && !is_closed(0o601));
    }
}
