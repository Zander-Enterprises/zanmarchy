//! The owner's yes to the cloud model for a project (#253): asked and given in
//! two calls, taken back at once, and looked at before each question and
//! request. No command reaches it yet. See "The yes" in docs/rook-cloud.md.

use std::path::{Path, PathBuf};

use super::folders::{folder_label, project_of_chat, project_of_folder};
use super::view::{ChatError, ErrorKind};
use super::{Chats, Desk, Inner, Now};
use crate::confirm::{Action, Dangerous, Question, Refused, State};
use crate::store::{Session, SessionId, cloud::identity};

impl Now {
    /// Refuses a cloud question unless its project is allowed now.
    pub(super) fn may_go_to_cloud(
        &mut self,
        desk: &Desk,
        session: &Session,
    ) -> Result<(), ChatError> {
        let project = cloud_project(session)?;
        let why = match self.store(desk)?.cloud_allowed(&project) {
            Ok(true) => return Ok(()),
            Ok(false) => {
                "this project isn't allowed to go to the cloud, so nothing was sent. Allow it, \
                 or choose a model on this PC"
            }
            // The store's words could name the project's path.
            Err(_) => "Rook couldn't check that this project is allowed, so nothing was sent",
        };
        Err(ChatError::new(ErrorKind::Refused, why))
    }
}

/// The project whose text a cloud chat sends. Home is never asked about.
fn cloud_project(session: &Session) -> Result<PathBuf, ChatError> {
    project_of_chat(&session.folder).ok_or(ChatError::new(
        ErrorKind::Refused,
        "Home chats stay on this PC; only a project can be allowed for the cloud",
    ))
}

impl Chats {
    /// Ends the cloud answer that chat `id` is writing, if it is one. A local
    /// answer goes on.
    pub(super) fn stop_cloud_answer(&self, id: i64) {
        let answer = {
            let now = self.inner.lock();
            let live = now.live.get(&SessionId(id));
            let writing = live.and_then(|live| live.writing.as_ref());
            let in_cloud = writing.filter(|writing| writing.cloud_project.is_some());
            in_cloud.map(|writing| writing.answer)
        };
        if let Some(answer) = answer {
            self.stop(id, answer.0);
        }
    }

    /// The question whether the project of chat `id` may go to the cloud.
    /// Nothing is recorded until its token comes back to `allow_cloud`.
    pub fn ask_cloud(&self, id: i64) -> Result<Question, ChatError> {
        let inner = &self.inner;
        let (session, project) = inner.cloud_chat(SessionId(id))?;
        inner.usable(&session.folder)?;
        let description = format!(
            "Allow the project {} to go to DeepSeek Flash, a cloud model? What you then ask it \
             there leaves this PC.",
            folder_label(&project)
        );
        let state = folder_state(identity(&project)?);
        let question = inner
            .asked
            .ask(&project, allowing(&project), state, description);
        question.map_err(|error| ChatError::new(ErrorKind::Internal, error.to_string()))
    }

    /// The owner's yes to the question that `ask_cloud` asked with `token`.
    pub fn allow_cloud(&self, id: i64, token: Option<&str>) -> Result<(), ChatError> {
        let inner = &self.inner;
        let (session, project) = inner.cloud_chat(SessionId(id))?;
        inner.usable(&session.folder)?;
        let seen = identity(&project)?;
        // Held from the check on, so that a withdrawal can't come between them.
        let mut now = inner.lock();
        inner
            .asked
            .check(token, &project, &allowing(&project), &folder_state(seen))
            .map_err(unconfirmed)?;
        now.store(&inner.desk)?.allow_cloud(&project, seen)?;
        Ok(())
    }

    /// Takes back the yes for the project of chat `id`, ends its cloud answers
    /// and stops the cloud server. It may take as long as that server does.
    pub fn withdraw_cloud(&self, id: i64) -> Result<(), ChatError> {
        let inner = &self.inner;
        let (_, project) = inner.cloud_chat(SessionId(id))?;
        // A folder that can't be looked at doesn't keep a server running.
        let real = project.canonicalize().ok();
        let is_theirs = |folder: &Path| {
            real.as_ref()
                .is_none_or(|real| project_of_folder(folder) == *real)
        };
        // First, as all that follows may have to wait.
        (inner.desk.close_cloud)(&is_theirs);
        let mut now = inner.lock();
        inner.asked.forget(&project, &allowing(&project));
        let kept = now
            .store(&inner.desk)
            .and_then(|store| Ok(store.withdraw_cloud(&project)?))
            .map_err(still_allowed);
        // Even if the store failed: nothing is sent for an answer that ended.
        self.end_all(
            now,
            |writing| writing.cloud_project.as_ref() == Some(&project),
            "you stopped sending this project to the cloud",
        );
        (inner.desk.stop_cloud)(&is_theirs);
        kept.map(drop)
    }

    /// Whether the relay may send a request for chat `id` now: an answer of it
    /// is being written in the cloud, its folder leads where it did, and the
    /// owner's yes still holds. Any doubt is no.
    pub fn may_send_to_cloud(&self, id: i64) -> bool {
        self.inner.may_send_to_cloud(SessionId(id)).is_some()
    }
}

impl Inner {
    /// The chat and the project it would send.
    fn cloud_chat(&self, id: SessionId) -> Result<(Session, PathBuf), ChatError> {
        let mut now = self.lock();
        let session = now.store(&self.desk)?.session(id)?;
        let session = session.ok_or(ChatError::no_session(id))?;
        let project = cloud_project(&session)?;
        Ok((session, project))
    }

    pub(super) fn may_send_to_cloud(&self, id: SessionId) -> Option<()> {
        let (answer, real_folder, session) = {
            let mut now = self.lock();
            let writing = now.live.get(&id)?.writing.as_ref()?;
            let (answer, folder) = (writing.answer, writing.folder.clone());
            let session = now.store(&self.desk).ok()?.session(id).ok()??;
            (answer, folder, session)
        };
        // Looking at the folder may be slow, so without the lock.
        if self.usable(&session.folder).ok()? != real_folder {
            return None;
        }
        let mut now = self.lock();
        // Stopped or withdrawn meanwhile, it is gone.
        let project = now.writing(id, answer).ok()?.cloud_project.clone()?;
        let allowed = now.store(&self.desk).ok()?.cloud_allowed(&project);
        allowed.ok()?.then_some(())
    }
}

/// What a yes is for, beside the folder it was asked about.
fn allowing(project: &Path) -> Action {
    Action {
        kind: Dangerous::CloudAllow,
        target: project.to_string_lossy().into_owned(),
    }
}

/// The store would not give the yes up, and the owner has to know that.
fn still_allowed(mut error: ChatError) -> ChatError {
    error.message = format!("the project is still allowed; try again. {}", error.message);
    error
}

fn folder_state((inode, born_ns): (i64, i64)) -> State {
    State::new(&[("folder", &format!("{inode} {born_ns}"))])
}

fn unconfirmed(why: Refused) -> ChatError {
    let why = match why {
        Refused::StateChanged => "The project's folder was replaced after you were asked, so \
                                  nothing was allowed. Ask again."
            .to_string(),
        other => other.to_string(),
    };
    ChatError::new(ErrorKind::Refused, why)
}
