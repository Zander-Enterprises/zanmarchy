//! One-use confirmations for the actions that can lose work, shared by the Git
//! screen, the hub and a chat's undo. A first call describes the action and
//! returns a token; the action runs only when that token comes back, once,
//! within a few minutes, for the same place (a repository, the hub's switch or a
//! file), action and state. There is no "don't ask again". The caller keeps
//! others out from the check until the action has run: by a lock, as
//! `Git::change_confirmed` does, or by the chat's undo flag.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::random::random_hex;

/// How long the owner has to answer.
pub const TIME_TO_ANSWER: Duration = Duration::from_secs(5 * 60);

/// The actions that always ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dangerous {
    ForcePush,
    Discard,
    DeleteBranch,
    /// A chat's worktree, with the ignored files in it.
    RemoveWorktree,
    DeleteStash,
    MergeIntoDefault,
    /// From GitHub, while Forgejo gives no answer.
    PullUnchecked,
    /// Merging a pull request on a host.
    MergePullRequest,
    /// Replacing the last commit.
    Amend,
    /// Taking the last commit off its branch.
    UndoCommit,
    /// Deleting the connected server's address and token (`hub`).
    DisconnectServer,
    /// Taking back a file Rook wrote in a chat (`chat::undo`).
    UndoChange,
    /// Starting the server's backup to one drive (`hub`).
    BackUpNow,
    /// Letting a project's text go to the cloud model (`chat::cloud`).
    CloudAllow,
}

/// One action on one thing: a branch, a stash, a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub kind: Dangerous,
    pub target: String,
}

/// How things stood when the owner was asked, such as the branch and commit, or
/// a file's content id. The caller reads it again just before acting; any
/// difference means the owner is asked again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State(Vec<(String, String)>);

impl State {
    pub fn new(parts: &[(&str, &str)]) -> State {
        State(
            parts
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }

    /// The names of the parts that differ in `now`, for saying what changed.
    /// Both must have the same parts.
    pub(super) fn changed(&self, now: &State) -> Vec<&str> {
        let both = self.0.iter().zip(&now.0);
        let differ = both.filter(|(shown, now)| shown != now);
        differ.map(|((name, _), _)| name.as_str()).collect()
    }
}

/// What the owner sees, and the token their answer carries back. Not
/// `Serialize`: each command sends a view of its own, so that words from a
/// repository are cleaned on the way (`git::exchange::QuestionView`).
#[derive(Clone, Debug)]
pub struct Question {
    pub description: String,
    pub token: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The action came without a confirmation.
    NotConfirmed,
    /// The token was used already, replaced by a newer question, or never
    /// given out.
    Unknown,
    /// The owner answered too late.
    Expired,
    OtherRepository,
    OtherAction,
    /// The branch, commit or file changed after the owner was asked.
    StateChanged,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Refused::NotConfirmed => "This action needs your confirmation first.",
            Refused::Unknown => "That confirmation was already used; please confirm again.",
            Refused::Expired => "That confirmation has expired; please confirm again.",
            Refused::OtherRepository | Refused::OtherAction => {
                "That confirmation was for something else; please confirm again."
            }
            Refused::StateChanged => {
                "The repository changed after you confirmed; please check and confirm again."
            }
        })
    }
}

impl std::error::Error for Refused {}

struct Pending {
    place: PathBuf,
    action: Action,
    state: State,
    asked: Instant,
}

pub struct Confirmations {
    pending: Mutex<HashMap<String, Pending>>,
    time_to_answer: Duration,
    /// Run by each `check`, for a test of where it is called.
    #[cfg(test)]
    watch: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Default for Confirmations {
    fn default() -> Self {
        Confirmations::with_time(TIME_TO_ANSWER)
    }
}

impl Confirmations {
    pub fn new() -> Confirmations {
        Confirmations::default()
    }

    pub(crate) fn with_time(time_to_answer: Duration) -> Confirmations {
        Confirmations {
            pending: Mutex::new(HashMap::new()),
            time_to_answer,
            #[cfg(test)]
            watch: Default::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn at_each_check(&self, watch: impl Fn() + Send + Sync + 'static) {
        let _ = self.watch.set(Box::new(watch));
    }

    /// Records what the owner is being asked to confirm. An older question for
    /// the same place and action, and every expired one, is dropped.
    pub fn ask(
        &self,
        place: &Path,
        action: Action,
        state: State,
        description: String,
    ) -> std::io::Result<Question> {
        // 128 random bits, so a token cannot be guessed.
        let token = random_hex::<16>()?;
        let pending = Pending {
            place: key(place),
            action,
            state,
            asked: Instant::now(),
        };
        let mut all = self.lock();
        all.retain(|_, p| {
            p.asked.elapsed() <= self.time_to_answer
                && !(p.place == pending.place && p.action == pending.action)
        });
        all.insert(token.clone(), pending);
        Ok(Question { description, token })
    }

    /// Drops the question for this place and action, so that no yes to it
    /// counts any more.
    pub(super) fn forget(&self, place: &Path, action: &Action) {
        let place = key(place);
        self.lock()
            .retain(|_, p| !(p.place == place && p.action == *action));
    }

    /// What the question with this token was about, for saying what changed.
    /// `check` still decides.
    pub(super) fn state_of(&self, token: &str) -> Option<State> {
        self.lock().get(token).map(|pending| pending.state.clone())
    }

    /// Uses up the token, whatever the outcome, and checks that it was given
    /// for this place, action and current state. In Git, only the runner,
    /// `discard`, `stash`, `merge` and `commit::last` call it, holding the
    /// repository's lock until the action has run, and `sync` before a pull,
    /// which compares the branch and commit again once it holds that lock. The
    /// hub's disconnect and Back up now call it holding the hub's own lock.
    /// `Chats::undo` calls
    /// it holding no lock: its chat is marked as undoing, and the writer looks at
    /// the file again before it changes it.
    pub(crate) fn check(
        &self,
        token: Option<&str>,
        place: &Path,
        action: &Action,
        state_now: &State,
    ) -> Result<(), Refused> {
        #[cfg(test)]
        if let Some(watch) = self.watch.get() {
            watch();
        }
        let token = token.ok_or(Refused::NotConfirmed)?;
        let pending = self.lock().remove(token).ok_or(Refused::Unknown)?;
        if pending.asked.elapsed() > self.time_to_answer {
            return Err(Refused::Expired);
        }
        let place = key(place);
        if pending.place != place {
            return Err(Refused::OtherRepository);
        }
        if pending.action != *action {
            return Err(Refused::OtherAction);
        }
        if pending.state != *state_now {
            return Err(Refused::StateChanged);
        }
        Ok(())
    }

    /// Makes every waiting question `by` older, for a test of a late answer.
    #[cfg(test)]
    pub(crate) fn age(&self, by: Duration) {
        for pending in self.lock().values_mut() {
            pending.asked = pending.asked.checked_sub(by).unwrap();
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Pending>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn key(place: &Path) -> PathBuf {
    place.canonicalize().unwrap_or_else(|_| place.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delete(branch: &str) -> Action {
        Action {
            kind: Dangerous::DeleteBranch,
            target: branch.into(),
        }
    }

    fn at(commit: &str) -> State {
        State::new(&[("branch", "topic"), ("commit", commit)])
    }

    fn ask(c: &Confirmations, repo: &str) -> String {
        c.ask(
            Path::new(repo),
            delete("topic"),
            at("abc"),
            "Delete branch topic".into(),
        )
        .unwrap()
        .token
    }

    #[test]
    fn a_confirmation_works_once() {
        let c = Confirmations::new();
        let token = ask(&c, "/r");
        c.check(Some(&token), Path::new("/r"), &delete("topic"), &at("abc"))
            .unwrap();
        assert_eq!(
            c.check(Some(&token), Path::new("/r"), &delete("topic"), &at("abc"))
                .unwrap_err(),
            Refused::Unknown
        );
    }

    #[test]
    fn no_confirmation_or_an_invented_one_is_refused() {
        let c = Confirmations::new();
        ask(&c, "/r");
        let refused = |t| c.check(t, Path::new("/r"), &delete("topic"), &at("abc"));
        assert_eq!(refused(None).unwrap_err(), Refused::NotConfirmed);
        assert_eq!(refused(Some("guess")).unwrap_err(), Refused::Unknown);
    }

    #[test]
    fn a_confirmation_fails_for_another_action_or_repository() {
        let c = Confirmations::new();
        let other_kind = Action {
            kind: Dangerous::ForcePush,
            target: "topic".into(),
        };
        let token = ask(&c, "/r");
        assert_eq!(
            c.check(Some(&token), Path::new("/r"), &other_kind, &at("abc"))
                .unwrap_err(),
            Refused::OtherAction
        );
        let token = ask(&c, "/r");
        assert_eq!(
            c.check(Some(&token), Path::new("/r"), &delete("main"), &at("abc"))
                .unwrap_err(),
            Refused::OtherAction
        );
        let token = ask(&c, "/r");
        assert_eq!(
            c.check(Some(&token), Path::new("/s"), &delete("topic"), &at("abc"))
                .unwrap_err(),
            Refused::OtherRepository
        );
        // A refused attempt uses the token up too.
        assert_eq!(
            c.check(Some(&token), Path::new("/r"), &delete("topic"), &at("abc"))
                .unwrap_err(),
            Refused::Unknown
        );
    }

    #[test]
    fn a_confirmation_fails_after_the_state_changed() {
        let c = Confirmations::new();
        let token = ask(&c, "/r");
        assert_eq!(
            c.check(Some(&token), Path::new("/r"), &delete("topic"), &at("def"))
                .unwrap_err(),
            Refused::StateChanged
        );
        let token = ask(&c, "/r");
        let elsewhere = State::new(&[("branch", "other"), ("commit", "abc")]);
        assert_eq!(
            c.check(Some(&token), Path::new("/r"), &delete("topic"), &elsewhere)
                .unwrap_err(),
            Refused::StateChanged
        );
    }

    #[test]
    fn a_confirmation_expires() {
        let c = Confirmations::with_time(std::time::Duration::from_millis(50));
        let token = ask(&c, "/r");
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(
            c.check(Some(&token), Path::new("/r"), &delete("topic"), &at("abc"))
                .unwrap_err(),
            Refused::Expired
        );
    }

    #[test]
    fn a_new_question_replaces_the_old_one_and_drops_expired_ones() {
        let c = Confirmations::with_time(std::time::Duration::from_millis(200));
        let old = ask(&c, "/r");
        c.ask(Path::new("/s"), delete("topic"), at("abc"), "x".into())
            .unwrap();
        ask(&c, "/r");
        assert_eq!(c.lock().len(), 2);
        assert_eq!(
            c.check(Some(&old), Path::new("/r"), &delete("topic"), &at("abc"))
                .unwrap_err(),
            Refused::Unknown
        );
        std::thread::sleep(std::time::Duration::from_millis(300));
        ask(&c, "/t");
        assert_eq!(c.lock().len(), 1, "expired questions stayed");
    }

    /// The Git page and the chats hold their own, so a yes given to one is
    /// none to the other.
    #[test]
    fn a_yes_given_elsewhere_is_no_yes_here() {
        let (git, chats) = (Confirmations::new(), Confirmations::new());
        let token = ask(&chats, "/r");
        assert_eq!(
            git.check(Some(&token), Path::new("/r"), &delete("topic"), &at("abc"))
                .unwrap_err(),
            Refused::Unknown
        );
    }

    #[test]
    fn tokens_differ() {
        let c = Confirmations::new();
        assert_ne!(ask(&c, "/r"), ask(&c, "/r"));
        assert_eq!(ask(&c, "/r").len(), 32);
    }
}
