//! Rook runs one engine server, and a new conversation replaces it. So a chat
//! asks the engine only once no other chat's answer is under way.

use super::view::{ChatError, ErrorKind};
use super::{Inner, Now, Writing};
use crate::engines::EngineError;
use crate::policy::Refusal;
use crate::store::{MessageId, SessionId};

impl Now {
    /// The answers that other chats have under way.
    fn others(&self, id: SessionId) -> impl Iterator<Item = (SessionId, &Writing)> {
        let writing = self.live.iter().filter(move |(other, _)| **other != id);
        writing.filter_map(|(other, live)| Some((*other, live.writing.as_ref()?)))
    }

    /// Refuses a new answer behind one that waits for the owner, and behind one
    /// that another chat already waits for: only one waits, so none queue up.
    pub(super) fn may_ask_beside(&self, id: SessionId) -> Result<(), ChatError> {
        let refused = |other: SessionId, why: &str| {
            let mut error = ChatError::new(ErrorKind::OtherChat, why);
            error.chat = Some(other.0);
            Err(error)
        };
        if let Some((other, _)) = self.others(id).find(|(_, writing)| writing.card.is_some()) {
            return refused(
                other,
                "another chat waits for your answer, so nothing was sent. Answer its card or \
                 press Stop there, then try again",
            );
        }
        let oldest = self.others(id).min_by_key(|(_, writing)| writing.answer.0);
        match oldest {
            Some((other, _)) if self.others(id).count() > 1 => refused(
                other,
                "another chat is still answering and one more waits for it, so nothing was \
                 sent. Try again when they have ended",
            ),
            _ => Ok(()),
        }
    }
}

impl Inner {
    /// Waits, before the engine hears of `answer`, until no other chat's older
    /// answer is under way. Ends it instead once one of those asks the owner,
    /// who may be looking at this chat.
    pub(super) fn wait_for_other_chats(
        &self,
        id: SessionId,
        answer: MessageId,
    ) -> Result<(), EngineError> {
        let mut now = self.lock();
        loop {
            now.writing(id, answer)?;
            // Whether each older answer of another chat is at a card.
            let older: Vec<bool> = now
                .others(id)
                .filter(|(_, writing)| writing.answer.0 < answer.0)
                .map(|(_, writing)| writing.card.is_some())
                .collect();
            if older.is_empty() {
                return Ok(());
            }
            if older.contains(&true) {
                return Err(EngineError::Refused(Refusal::new(
                    "another chat waits for your answer, so this question did not reach the \
                     model. Answer its card or press Stop there, then press Retry"
                        .into(),
                )));
            }
            now = self.wait(now);
        }
    }
}
