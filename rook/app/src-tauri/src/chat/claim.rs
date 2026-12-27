//! Keeps chats out of a folder while Rook removes it.

use std::path::{Path, PathBuf};

use super::view::{ChatError, ErrorKind};
use super::{Chats, Inner, Now};

/// Chats start no work in the folder until this is dropped.
pub(crate) struct Claim<'a> {
    inner: &'a Inner,
    folder: PathBuf,
}

/// Whether one of two real folders is or holds the other.
pub(super) fn overlap(one: &Path, other: &Path) -> bool {
    one.starts_with(other) || other.starts_with(one)
}

impl Now {
    /// Refuses a new answer in a folder that is being removed.
    pub(super) fn may_work_in(&self, folder: &Path) -> Result<(), ChatError> {
        if self.claimed.iter().any(|claimed| overlap(claimed, folder)) {
            let why = "Rook is removing a worktree in this folder; try again in a moment";
            return Err(ChatError::new(ErrorKind::Busy, why));
        }
        Ok(())
    }

    /// Refuses while a chat answers, waits for a yes or is still ending in
    /// `folder`, or undoes a change anywhere: an undo's folder isn't kept here.
    fn idle_in(&self, folder: &Path) -> Result<(), ChatError> {
        for (id, live) in &self.live {
            let is_there =
                (live.writing.is_some() || live.has_thread) && overlap(&live.folder, folder);
            if !live.is_undoing && !is_there {
                continue;
            }
            self.at_rest(*id).map_err(|mut why| {
                why.message = format!("A chat is at work in this folder: {}.", why.message);
                why
            })?;
        }
        Ok(())
    }
}

impl Chats {
    /// Refuses while a chat is at work in `folder`, a real path.
    pub(crate) fn idle_in(&self, folder: &Path) -> Result<(), ChatError> {
        self.inner.lock().idle_in(folder)
    }

    /// Refuses as `idle_in` does, and else keeps chats out of `folder`. A
    /// conversation Rook kept for it is ended first.
    pub(crate) fn claim_folder(&self, folder: &Path) -> Result<Claim<'_>, ChatError> {
        let mut now = self.inner.lock();
        if now.closing {
            return Err(ChatError::new(ErrorKind::Closing, "Rook is closing"));
        }
        now.idle_in(folder)?;
        now.claimed.push(folder.to_path_buf());
        let kept = now
            .kept
            .take_if(|kept| kept.real_folder.starts_with(folder));
        drop(now);
        // Made first, so that a panic below does not leave the folder claimed.
        let claim = Claim {
            inner: &self.inner,
            folder: folder.to_path_buf(),
        };
        // Ending a conversation may take a while, so not under the lock.
        drop(kept);
        Ok(claim)
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        let mut now = self.inner.lock();
        let held = now.claimed.iter().position(|one| *one == self.folder);
        if let Some(held) = held {
            now.claimed.swap_remove(held);
        }
    }
}
