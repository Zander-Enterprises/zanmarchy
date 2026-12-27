//! What the owner's yes to a change, or to its undo, lets Rook write (#59).
//! Only this module can make a `WriteOrder`, so nothing else can have `writer`
//! touch a file.

use std::ffi::OsString;
use std::fmt::Display;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Action, Approval, Call, Field, Mode, Policy, Refusal, Session, Tool, Verdict};
use crate::change::{Before, Proposal};
use crate::memory::EngineKind;
use crate::replacer::Folder;

/// An undo, spelled as a call so that it gets every check of a write. No
/// engine's adapter lists it, so no engine can ask for it.
const UNDO: Tool = Tool {
    name: "undo",
    action: Action::Write,
    fields: &[("path", Field::Path)],
};

/// The right to write one file with exactly the bytes its card showed, or to
/// take back such a write.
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

    /// The same order for the file `before`, as it was read just now.
    pub(crate) fn replacing(mut self, before: Before) -> WriteOrder {
        self.0.before = Some(before);
        self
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
        let written = approval.call.paths().join(", ");
        let failed = |error: io::Error| {
            let why = not_written(&written, "Rook can't open its folder.");
            with_system_words(why, &error)
        };
        let order = self.order(&approval, proposal.after.clone());
        let mut order = order.map_err(failed)?.ok_or_else(no_change)?;
        order.before = proposal.before.clone();
        order.added = proposal.diff.added;
        order.removed = proposal.diff.removed;
        Ok(WriteOrder(order))
    }

    /// The order to take back a write to the file at `below` in the chat's
    /// `folder`, after every check a write of it gets. `bytes` are what is to be
    /// there again. The caller says which file is there now (`replacing`).
    pub(crate) fn approve_undo(
        &self,
        folder: PathBuf,
        below: &str,
        bytes: Vec<u8>,
    ) -> Result<WriteOrder, Refusal> {
        let session = Session {
            folder,
            mode: Mode::AskAlways,
            // The owner's own undo: nothing of it goes to an engine.
            engine: EngineKind::Local,
        };
        let call = Call::read(&[UNDO], UNDO.name, json!({ "path": below }))?;
        let approval = match self.judge(&session, call) {
            Verdict::Ask(approval) => approval,
            Verdict::Refuse(why) => return Err(why),
        };
        let failed = |error: io::Error| {
            with_system_words(Refusal::new("Rook can't open its folder.".into()), &error)
        };
        let order = self.order(&approval, bytes).map_err(failed)?;
        order.map(WriteOrder).ok_or_else(no_change)
    }

    /// The one file of a judged write, its folder opened through no link. None
    /// if the call is no such write. The caller fills in what is there.
    fn order(&self, approval: &Approval, bytes: Vec<u8>) -> io::Result<Option<FileOrder>> {
        // Nothing but a write makes a change. A mode's yes to one can't get
        // past `judge_again`, which lets a mode say yes to reading alone.
        let is_write = approval.call.action == Action::Write;
        let ([target], [written]) = (approval.targets.as_slice(), approval.call.paths()) else {
            return Ok(None);
        };
        if !is_write {
            return Ok(None);
        }
        let chat_folder = approval.session.folder.clone();
        let below = target.path.strip_prefix(&chat_folder).ok();
        let Some((below, name)) = below.and_then(|below| Some((below, below.file_name()?))) else {
            return Ok(None);
        };
        let parent = below.parent().unwrap_or(Path::new(""));
        let folder = Folder::real(&chat_folder).and_then(|top| top.down_while_there(parent))?;
        let missing = parent.strip_prefix(folder.below()).unwrap_or(parent);
        let missing = missing.iter().map(OsString::from).collect();
        Ok(Some(FileOrder {
            before: None,
            home: self.home().to_path_buf(),
            below: below.to_path_buf(),
            asked_path: written.to_string(),
            name: name.into(),
            missing,
            folder,
            chat_folder,
            bytes,
            added: 0,
            removed: 0,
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
