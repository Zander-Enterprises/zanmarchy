//! What the owner's yes to a change lets Rook write (#59). Only this module can
//! make a `WriteOrder`, so nothing else can have `writer` touch a file.

use std::ffi::OsString;
use std::fmt::Display;
use std::io;
use std::path::{Path, PathBuf};

use super::{Action, Approval, Policy, Refusal};
use crate::change::{Before, Proposal};
use crate::replacer::Folder;

/// The right to write one file with exactly the bytes its card showed.
pub(crate) struct WriteOrder(FileOrder);

/// What the order says, for the writer to read.
pub(crate) struct FileOrder {
    /// The file to replace, as the card read it. None for a new one.
    pub(crate) before: Option<Before>,
    /// The home folder: a change is made only on its drive.
    pub(crate) home: PathBuf,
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
    pub(crate) fn file(&self) -> &FileOrder {
        &self.0
    }
}

impl Policy {
    /// Turns the owner's yes to a change into the order to write it. The call is
    /// judged again as for `approve`, then its folder is opened through no link.
    /// Whether a change can be made there at all, the writer asks.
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
        if !is_write {
            return Err(no_change());
        }
        let chat_folder = approval.session.folder.clone();
        let below = target.path.strip_prefix(&chat_folder).ok();
        let Some((below, name)) = below.and_then(|below| Some((below, below.file_name()?))) else {
            return Err(no_change());
        };
        let parent = below.parent().unwrap_or(Path::new(""));
        let failed = |why, error: io::Error| with_system_words(not_written(written, why), &error);
        let folder = Folder::real(&chat_folder).and_then(|top| top.down_while_there(parent));
        let folder = folder.map_err(|error| failed("Rook can't open its folder.", error))?;
        let missing = parent.strip_prefix(folder.below()).unwrap_or(parent);
        let missing = missing.iter().map(OsString::from).collect();
        Ok(WriteOrder(FileOrder {
            before: proposal.before.clone(),
            home: self.home().to_path_buf(),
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

/// Refuses a yes that would change a file by any route but one: Rook writing the
/// file the card showed. No engine may change a file.
pub(super) fn no_change() -> Refusal {
    Refusal::new(
        "Rook changes a file only from a card that shows the change, so nothing was changed".into(),
    )
}

/// What the model and the owner read when a file they said yes to isn't
/// written. `why` is one sentence, without a path of the owner's.
pub(crate) fn not_written(written: &str, why: &str) -> Refusal {
    Refusal::new(format!(
        "Rook did not write {written:?}: {why} The file was not changed."
    ))
}

/// What the system said, as a sentence for the owner alone: it can name paths
/// that a model mustn't learn of.
pub(crate) fn said_by_system(error: &dyn Display) -> String {
    format!("The system said: {error}.")
}

/// The refusal `why`, with what the system said for the owner.
pub(crate) fn with_system_words(why: Refusal, error: &dyn Display) -> Refusal {
    Refusal::with_detail(why.to_string(), said_by_system(error))
}
