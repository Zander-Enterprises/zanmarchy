//! What a chat's model is told before the owner's message, and the owner's own
//! words for each role of the team. See docs/rook-team.md.

use std::collections::HashMap;

use super::prompt::{LEAST_HISTORY, Repeated, with_history};
use super::view::{ChatError, ErrorKind};
use super::{Chats, Job};
use crate::engines::Conversation;
use crate::policy::Policy;
use crate::store::notes::Note;
use crate::store::{Store, StoreError};
use crate::team::bible::Bible;
use crate::team::jobs::Models;
use crate::team::orientation::Rules;
use crate::team::{MAX_WORDS, Role, RoleView};

/// The words for `role`: the owner's, or else Rook's.
pub(super) fn words(store: &Store, role: Role) -> Result<String, StoreError> {
    let own = store.role_words(role)?;
    Ok(own.unwrap_or_else(|| role.default_words().to_string()))
}

/// Room for what Rook writes around the rules, in bytes.
const AROUND_RULES: usize = 2 * 1024;

/// The first message of a new conversation: the rules, the `notes`, what was said
/// before and the question. `conversation` is the one that gets it. With it, what the
/// owner is told once it is sent, if the project's rules aren't in it.
pub(super) fn first_prompt(
    job: &Job,
    notes: &[Note],
    policy: &Policy,
    conversation: &Conversation,
) -> (Repeated, Option<String>) {
    let longest = conversation.longest_first_prompt();
    let context = job.chosen.max_message;
    // A model with more room gets longer rules. The history gives way to them.
    let most = context.max(LEAST_HISTORY) / 4 * 3;
    // Rules that leave no room for the question would have every message refused.
    let left = longest.map(|longest| longest.saturating_sub(job.question.len() + AROUND_RULES));
    let limit = left.map_or(most, |left| most.min(left));
    let bible = match job.project.is_some() {
        true => Bible::read(
            policy,
            conversation.engine_kind(),
            &job.real_folder,
            limit.saturating_sub(job.words.len()),
        ),
        false => Bible::None,
    };
    let note = bible.note();
    let words = job.words.clone();
    let rules = Rules { bible, words }.for_chat();
    let rules = rules.as_deref();
    let repeated = with_history(rules, &job.said, &job.question, notes, context, longest);
    (repeated, note)
}

impl Chats {
    /// The owner's own words for the roles that have some.
    pub(crate) fn own_words(&self) -> Result<HashMap<&'static str, String>, ChatError> {
        let own = |view: RoleView| Some((view.role.key(), view.words?));
        Ok(self.roles()?.into_iter().filter_map(own).collect())
    }

    /// Which models did the last job. None before the first one, or if what is
    /// saved can't be read any more.
    pub(crate) fn team_models(&self) -> Result<Option<Models>, ChatError> {
        let inner = &self.inner;
        let saved = inner.lock().store(&inner.desk)?.team_models()?;
        Ok(saved.and_then(|text| serde_json::from_str(&text).ok()))
    }

    pub(crate) fn set_team_models(&self, models: &Models) -> Result<(), ChatError> {
        let text = serde_json::to_string(models)
            .map_err(|error| ChatError::new(ErrorKind::Internal, error.to_string()))?;
        let inner = &self.inner;
        Ok(inner.lock().store(&inner.desk)?.set_team_models(&text)?)
    }

    /// Every role, with what it is told.
    pub fn roles(&self) -> Result<Vec<RoleView>, ChatError> {
        let inner = &self.inner;
        let mut now = inner.lock();
        let store = now.store(&inner.desk)?;
        let view = |role| Ok(RoleView::new(role, store.role_words(role)?));
        Role::ALL.into_iter().map(view).collect()
    }

    /// Saves the owner's words for `role`, or goes back to Rook's where there are
    /// none. A chat hears of it with its next message. Returns the role as it is now.
    pub fn set_role_words(&self, role: Role, words: &str) -> Result<RoleView, ChatError> {
        let words = words.trim();
        if words.len() > MAX_WORDS {
            let limit = MAX_WORDS / 1024;
            let why = format!("these words are too long; a role takes at most {limit} KiB");
            return Err(ChatError::new(ErrorKind::TooLong, why));
        }
        let words = (!words.is_empty() && words != role.default_words()).then_some(words);
        let inner = &self.inner;
        inner
            .lock()
            .store(&inner.desk)?
            .set_role_words(role, words)?;
        Ok(RoleView::new(role, words.map(str::to_string)))
    }
}
