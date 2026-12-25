//! What the owner's yes to a change lets Rook write (#59). Only this module can
//! make a `WriteOrder`, so nothing else can have `writer` touch a file.

use std::ffi::OsString;
use std::fmt::Display;
use std::io;
use std::path::{Path, PathBuf};

use super::{Action, Approval, Policy, Refusal};
use crate::change::{Proposal, why_impossible_in};
use crate::replacer::Folder;

/// The right to create one file with exactly the bytes its card showed.
pub(crate) struct WriteOrder(NewFile);

/// What the order says, for the writer to read.
pub(crate) struct NewFile {
    /// The chat's folder, and the file's path below it.
    pub(crate) chat_folder: PathBuf,
    pub(crate) below: PathBuf,
    /// The path as the engine asked for it, to name the file to it.
    pub(crate) asked_path: String,
    /// The nearest folder that is there, held open since it was judged.
    pub(crate) folder: Folder,
    /// The folders under it that are still to make, the outermost first.
    pub(crate) missing: Vec<OsString>,
    pub(crate) name: OsString,
    pub(crate) bytes: Vec<u8>,
    /// Lines the card showed as added and removed.
    pub(crate) added: usize,
    pub(crate) removed: usize,
}

impl WriteOrder {
    pub(crate) fn file(&self) -> &NewFile {
        &self.0
    }
}

impl Policy {
    /// Turns the owner's yes to a new file into the order to create it. The call
    /// is judged again as for `approve`, then its folder is opened through no
    /// link and asked what the card asked. A file that is there is not changed yet.
    pub(crate) fn approve_change(
        &self,
        approval: Approval,
        proposal: &Proposal,
    ) -> Result<WriteOrder, Refusal> {
        self.judge_again(&approval)?;
        // Nothing but a write makes a change. A mode's yes to one can't get
        // past `judge_again`, which lets a mode say yes to reading alone.
        let is_write = approval.call.action == Action::Write;
        let ([target], [written]) = (approval.targets.as_slice(), approval.call.paths()) else {
            return Err(no_change());
        };
        if !is_write || proposal.before.is_some() {
            return Err(no_change());
        }
        let chat_folder = approval.session.folder.clone();
        let below = target.path.strip_prefix(&chat_folder).ok();
        let Some((below, name)) = below.and_then(|below| Some((below, below.file_name()?))) else {
            return Err(no_change());
        };
        let parent = below.parent().unwrap_or(Path::new(""));
        let failed = |why, error: io::Error| system_said(not_written(written, why), &error, None);
        let folder = Folder::real(&chat_folder).and_then(|top| top.down_while_there(parent));
        let folder = folder.map_err(|error| failed("Rook can't open its folder.", error))?;
        match why_impossible_in(&folder, self.home()) {
            Ok(None) => {}
            Ok(Some(why)) => return Err(not_written(written, why)),
            Err(error) => {
                let why = "Rook couldn't check whether it can change this file safely.";
                return Err(failed(why, error));
            }
        }
        let missing = parent.strip_prefix(folder.below()).unwrap_or(parent);
        let missing = missing.iter().map(OsString::from).collect();
        Ok(WriteOrder(NewFile {
            below: below.to_path_buf(),
            asked_path: written.to_string(),
            name: name.into(),
            missing,
            folder,
            chat_folder,
            bytes: proposal.after.clone(),
            added: proposal.diff.added,
            removed: proposal.diff.removed,
        }))
    }
}

/// The answer to a yes for a change Rook can't make.
pub(super) fn no_change() -> Refusal {
    Refusal::new("Rook can't make a change yet, so nothing was changed".into())
}

/// What the model and the owner read when a file they said yes to isn't
/// written. `why` is one sentence, without a path of the owner's.
pub(crate) fn not_written(written: &str, why: &str) -> Refusal {
    Refusal::new(format!(
        "Rook did not write {written:?}: {why} The file was not changed."
    ))
}

/// `why`, with what the system said, and `more`, for the owner alone: both can
/// name paths that a model mustn't learn of.
pub(crate) fn system_said(why: Refusal, error: &dyn Display, more: Option<String>) -> Refusal {
    let mut detail = format!("The system said: {error}.");
    if let Some(more) = more {
        detail = format!("{detail} {more}");
    }
    Refusal::with_detail(why.to_string(), detail)
}
