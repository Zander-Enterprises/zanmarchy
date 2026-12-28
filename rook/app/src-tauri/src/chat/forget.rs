//! Forgetting a folder the owner chose: when it is refused, and what goes. No
//! file and no chat is deleted.

use super::Chats;
use super::view::{ChatError, ErrorKind};
use crate::store::projects::ProjectId;

impl Chats {
    /// Takes back the chosen folder with this number, so that no chat works
    /// there. Not while a chat of that folder is at work, nor if other chats are
    /// bound to it than `shown`, those the owner was told of.
    pub fn forget_project(&self, project: i64, shown: &[i64]) -> Result<(), ChatError> {
        let (inner, id) = (&self.inner, ProjectId(project));
        let mut now = inner.lock();
        if now.closing {
            return Err(ChatError::new(ErrorKind::Closing, "Rook is closing"));
        }
        let store = now.store(&inner.desk)?;
        // Forgotten already is no error.
        let Some(path) = store.project(id)? else {
            return Ok(());
        };
        let bound = store.sessions_in(&path)?;
        for &chat in &bound {
            now.at_rest(chat)?;
        }
        let mut shown = shown.to_vec();
        shown.sort_unstable();
        if !bound.iter().map(|chat| chat.0).eq(shown) {
            return Err(ChatError::new(
                ErrorKind::Changed,
                "the chats in that folder changed after you were asked. Read the question again",
            ));
        }
        now.store(&inner.desk)?.forget_project(id)?;
        // An answer that is about to begin looks at this.
        now.forgotten += 1;
        let kept = now.kept.take_if(|kept| kept.real_folder == path);
        drop(now);
        // Ending a conversation may take a while, so not under the lock.
        drop(kept);
        Ok(())
    }
}
