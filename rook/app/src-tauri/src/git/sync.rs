//! Exchanges commits with a server: fetch, a pull that only moves forward,
//! push, and a force-push with a lease. The push rule (`rule.rs`) decides where
//! a push may go. See docs/rook-git.md.

use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use super::branch::{Place, commit_at, quoted};
use super::confirm::{Action, Confirmations, Dangerous, Question, State};
use super::hosts::{self, Address, Remote};
use super::read::{Name, Reader, failed, hex, list, odd, plain, text};
use super::repos::{ASK_LIMIT, default_branch_now, is_protected};
use super::rule::{No, Rule, Side, Why, Write};
use super::run::{Args, Cancel, Deadline, GitError, Kind, Options, Output, classify};
use super::status::{Distance, Status};
use super::switch::{By, COMPARE_LIMIT, SwitchError, Switched, check_files, look_again, moving};

/// Long: the first fetch or push can carry a whole project, and a `pre-push`
/// hook may run tests.
const SERVER_LIMIT: Duration = Duration::from_secs(15 * 60);

/// How long finding out where the remotes lead may take.
const REMOTES_LIMIT: Duration = Duration::from_secs(60);

/// A push went through.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Pushed {
    pub branch: Name,
    pub remote: String,
    /// The branch follows the one on the server from now on.
    pub now_follows: bool,
    /// What Git, the hooks and the server wrote, such as a link.
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pulled {
    /// The server has nothing that is not here.
    NothingNew,
    Moved {
        commits: u32,
        files: Switched,
    },
}

/// Commits of one branch that only one of the two hosts has, as of the last
/// fetch from each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Between {
    pub only_forgejo: u32,
    pub only_github: u32,
}

/// The server refused a normal push, because it has commits that are not here.
/// Only `Server::push` makes one, and a force-push can't be asked for without.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejected {
    remote: String,
    branch: Name,
    commit: String,
}

/// What the owner is asked before a force-push.
#[derive(Clone, Debug)]
pub struct ToForce {
    /// Where the server's branch must still be.
    pub seen: String,
    /// Commits that the server's branch loses.
    pub lost: u32,
    pub question: Question,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncError {
    /// No remote leads to this host.
    NoRemote(Side),
    Unknown(Why),
    NoBranch,
    NoCommits,
    /// The server had no branch of this name at the last fetch.
    NotOnServer(Name),
    /// This setting would make Git do more than Rook asks for.
    Setting(String),
    /// `fetch.bundleURI` is set.
    Bundles,
    /// Both sides have commits the other one lacks. `theirs` is the server's
    /// branch as just fetched: give it to `merge::look`.
    BothSides {
        distance: Distance,
        theirs: Place,
    },
    /// A partial clone that lacks files of the new commits.
    MissingContent {
        remote: String,
        branch: Name,
    },
    /// The files here are in the way of a pull, or it ended in the middle.
    NotPulled(Box<SwitchError>),
    /// Ask the owner whether this repository, with the addresses in
    /// `Look::to_confirm`, is on GitHub only. After a yes, call
    /// `Rule::confirm_github_only` with those, and then push again.
    ConfirmGitHubOnly,
    Rejected(Rejected),
    /// Since Rook last saw the server's branch, someone pushed to it.
    Moved,
    /// A force-push needs a normal push that was refused first.
    PushFirst,
    /// What the server has must be fetched before it can be replaced.
    FetchFirst,
    DefaultBranch,
    /// The server did not say which branch is its default.
    DefaultUnknown,
    /// This remote does not push to just the address it fetches from.
    PushesElsewhere(String),
    /// The server or a hook on it said no, in these words.
    ServerRefused(String),
    /// Git or a hook here ended the push, in these words.
    NotPushed(String),
    /// Stopped after it began, or the connection was lost.
    MayHaveArrived(String),
    /// The addresses of this remote changed while the push ran.
    AddressesChanged(String),
    Offline(String),
    NoAccess(String),
    Failed(String),
    Git(GitError),
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let why = match self {
            SyncError::NoRemote(Side::Forgejo) => "No remote of this copy fetches from Forgejo.",
            SyncError::NoRemote(Side::GitHub) => "This copy has no GitHub remote.",
            SyncError::Unknown(why) => return write!(f, "{why}."),
            SyncError::NoBranch => {
                "You are on no branch, so there is nothing to pull or push: switch to a branch first."
            }
            SyncError::NoCommits => "This branch has no commits yet.",
            SyncError::NotOnServer(branch) => {
                return write!(
                    f,
                    "The server has no branch {}: push it first.",
                    branch.shown()
                );
            }
            SyncError::Setting(key) => {
                return write!(
                    f,
                    "The setting `{key}` would make Git exchange more than this branch, so nothing was done: remove it (`git config --show-origin --list` in a terminal shows which file it is in)."
                );
            }
            SyncError::Bundles => {
                "The setting `fetch.bundleURI` makes Git first download commits from another address, so nothing was fetched: remove it (`git config --show-origin --list` in a terminal shows which file it is in)."
            }
            SyncError::MissingContent { remote, branch } => {
                write!(
                    f,
                    "This clone was made without all files, and some new ones of the branch {} on {remote:?} are missing. Rook does not fetch them by itself: pull that branch once in a terminal",
                    branch.shown()
                )?;
                let typed = quoted(&Name::new(remote.as_bytes())).zip(quoted(branch));
                return match typed {
                    Some((remote, branch)) => {
                        write!(f, ", with `git pull --ff-only {remote} {branch}`.")
                    }
                    None => f.write_str("."),
                };
            }
            SyncError::BothSides { distance, theirs } => {
                return write!(
                    f,
                    "Both sides have new commits, {} here and {} on the server, so nothing was changed. To bring them together, merge {} into this branch.",
                    distance.ahead,
                    distance.behind,
                    theirs.short().shown()
                );
            }
            SyncError::NotPulled(why) => return not_pulled(f, why),
            SyncError::ConfirmGitHubOnly => return write!(f, "{}", No::NotConfirmed),
            SyncError::Rejected(_) => {
                "The server has commits on this branch that are not here, so it refused the push. Pull first. If there are new commits here too, a pull changes nothing: merge the server's branch into this one, and push again."
            }
            SyncError::Moved => {
                "Someone pushed to this branch after Rook last looked, so nothing was replaced: fetch, and look at what is new."
            }
            SyncError::PushFirst => {
                "Push normally first: a force-push is only for when the server refused that."
            }
            SyncError::FetchFirst => {
                "The server has commits that Rook has not seen yet: fetch first, and look at them."
            }
            SyncError::DefaultBranch => {
                "This is the server's default branch, so Rook never replaces it."
            }
            SyncError::DefaultUnknown => {
                "The server did not say which branch is its default. This could be it, so nothing was replaced."
            }
            SyncError::PushesElsewhere(remote) => {
                return write!(
                    f,
                    "{remote:?} does not push to just the address it fetches from, so Rook can't tell which branch is the default there, and nothing was replaced: compare the addresses with `git remote -v` in a terminal."
                );
            }
            SyncError::ServerRefused(message) => {
                return write!(f, "The server refused the push:\n{message}");
            }
            SyncError::NotPushed(message) => return write!(f, "Git did not push:\n{message}"),
            SyncError::MayHaveArrived(message) => {
                return write!(
                    f,
                    "The push was cut off, and the server may have taken it: fetch to see.\n{message}"
                );
            }
            SyncError::AddressesChanged(remote) => {
                return write!(
                    f,
                    "The addresses of {remote:?} changed while the push ran, so Rook can't tell where it went: check `git remote -v` in a terminal, and look on the server."
                );
            }
            SyncError::Offline(message) => {
                return write!(
                    f,
                    "The server can't be reached. What is here still works.\n{message}"
                );
            }
            SyncError::NoAccess(message) => {
                return write!(
                    f,
                    "The server has no such repository, or you have no access to it.\n{message}"
                );
            }
            SyncError::Failed(message) => return write!(f, "Git failed:\n{message}"),
            SyncError::Git(e) => return write!(f, "{e}"),
        };
        f.write_str(why)
    }
}

/// The reasons of a switch, in words that fit a pull.
fn not_pulled(f: &mut fmt::Formatter<'_>, why: &SwitchError) -> fmt::Result {
    match why {
        SwitchError::Unfinished(operation) => write!(
            f,
            "A {operation} is half finished here: finish or stop it before you pull."
        ),
        SwitchError::LocalChanges(files) => write!(
            f,
            "The new commits change files that are also changed here, so nothing was done. Commit your changes first, but not files that are left from a pull that ended in the middle:\n{}",
            list(&files.iter().collect::<Vec<_>>(), false)
        ),
        SwitchError::InTheWay(found) => write!(
            f,
            "The new commits would overwrite files that Git ignores or does not track, so nothing was done. Move or rename these first:\n{}",
            list(&found.files.iter().collect::<Vec<_>>(), found.more)
        ),
        SwitchError::TooManyChanges => f.write_str(
            "So many files are changed here that Rook can't tell whether the new commits change one of them too, so nothing was done. Commit your changes first, but not files that are left from a pull that ended in the middle.",
        ),
        SwitchError::NotSwitched(message) => {
            write!(f, "Git did not pull, and nothing changed:\n{message}")
        }
        why => write!(f, "{why}"),
    }
}

impl std::error::Error for SyncError {}

impl From<GitError> for SyncError {
    fn from(e: GitError) -> SyncError {
        match e {
            GitError::PushRefused(No::NotConfirmed) => SyncError::ConfirmGitHubOnly,
            e => SyncError::Git(e),
        }
    }
}

impl From<SwitchError> for SyncError {
    fn from(e: SwitchError) -> SyncError {
        SyncError::NotPulled(Box::new(e))
    }
}

/// One repository and the remote that one side of the host switcher uses.
/// Everything goes between the current branch and the branch of the same name
/// on that remote, whatever the branch's upstream is.
pub struct Server<'a> {
    reader: Reader<'a>,
    rule: &'a Rule,
    side: Side,
    remote: Remote,
}

/// What a force-push would do now.
#[derive(PartialEq, Eq)]
struct Force {
    branch: Name,
    commit: String,
    seen: String,
    lost: u32,
}

impl Force {
    fn state(&self) -> State {
        State::new(&[
            ("branch", &hex(self.branch.bytes())),
            ("commit", &self.commit),
            ("seen", &self.seen),
            ("lost", &self.lost.to_string()),
        ])
    }
}

impl<'a> Server<'a> {
    pub fn find(reader: Reader<'a>, rule: &'a Rule, side: Side) -> Result<Server<'a>, SyncError> {
        if side == Side::Forgejo && rule.store.now().forgejo_hosts.is_empty() {
            return Err(SyncError::Unknown(Why::NeverReached));
        }
        let within = Deadline::new(REMOTES_LIMIT, reader.cancel.cloned());
        let remote = rule.remote_of(reader.git, reader.path, side, &within)?;
        if reader.cancel.is_some_and(Cancel::is_cancelled) {
            return Err(GitError::Cancelled.into());
        }
        Ok(Server {
            reader,
            rule,
            side,
            remote: remote.ok_or(SyncError::NoRemote(side))?,
        })
    }

    pub fn remote(&self) -> &str {
        &self.remote.name
    }

    /// How far the current branch and the server's branch of the same name are
    /// apart, as of the last fetch or push. None when the server has no such
    /// branch. The distance in a `Status` is to the upstream, which can be
    /// another branch.
    pub fn distance(&self) -> Result<Option<Distance>, SyncError> {
        let (branch, commit) = on_branch(&self.reader.tracked_status()?)?;
        let Some(there) = self.seen(&branch)? else {
            return Ok(None);
        };
        Ok(Some(distance(&self.reader, &commit, &there)?))
    }

    /// When the last fetch that worked was, in seconds since 1970. None if the
    /// remote had another address then.
    pub fn last_fetch(&self) -> Option<i64> {
        self.rule.store.last_fetch(self.reader.path, &self.remote)
    }

    /// Whether the remote had another address at the last fetch.
    pub(super) fn was_elsewhere(&self) -> bool {
        let store = &self.rule.store;
        store.was_elsewhere(self.reader.path, &self.remote)
    }

    /// Looks at what the server has. The screen calls it when a repository is
    /// opened and when the owner asks. It changes no file and no local branch,
    /// and local work goes on meanwhile. Returns the time.
    pub fn fetch(&self) -> Result<i64, SyncError> {
        // Git would first get objects from that address.
        if self.is_set(r"^fetch\.bundleuri$", "fetch.bundleuri")? {
            return Err(SyncError::Bundles);
        }
        let args = Args::fetch_from(&self.remote.name);
        let options = Options {
            time_limit: SERVER_LIMIT,
            cancel: self.reader.cancel.cloned(),
            ..Options::default()
        };
        self.reader
            .git
            .run(self.reader.path, Kind::Fetch, &args, options)
            .map_err(explain)?;
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        let at = since.map_or(0, |since| since.as_secs().cast_signed());
        // If it can't be saved, it still counts until Rook closes.
        let _ = self
            .rule
            .store
            .remember_fetch(self.reader.path, &self.remote, at);
        Ok(at)
    }

    /// Fetches, and moves the current branch forward to what the server has.
    /// With new commits on both sides, or with a file in the way, nothing
    /// changes.
    pub fn pull(&self) -> Result<Pulled, SyncError> {
        self.fetch()?;
        let reader = &self.reader;
        // From the checks to the end, no other change by Rook can come between.
        let held = reader.git.hold(reader.path)?;
        let before = reader.tracked_status()?;
        if let Some(operation) = before.operation {
            return Err(SwitchError::Unfinished(operation).into());
        }
        let (branch, commit) = on_branch(&before)?;
        let Some(target) = self.seen(&branch)? else {
            return Err(SyncError::NotOnServer(branch));
        };
        let distance = distance(reader, &commit, &target)?;
        if distance.behind == 0 {
            return Ok(Pulled::NothingNew);
        }
        if distance.ahead > 0 {
            let folder = format!("{}/", self.remote.name);
            let theirs = Name::new(&[folder.as_bytes(), branch.bytes()].concat());
            return Err(SyncError::BothSides {
                distance,
                theirs: Place::Remote(theirs),
            });
        }
        let changes = match check_files(reader, &target, &before) {
            Err(SwitchError::MissingContent) => {
                return Err(SyncError::MissingContent {
                    remote: self.remote.name.clone(),
                    branch,
                });
            }
            checked => checked?,
        };

        let args = Args::fast_forward(&branch, &target);
        let ran = held.run(&args, moving(reader)).map(|output| output.stderr);
        // The owner's stop may just have ended the pull. Another one ends the
        // comparing.
        let within = Deadline::new(COMPARE_LIMIT, reader.cancel.map(Cancel::next));
        let arrived = |now: &Status| {
            now.branch.as_ref() == Some(&branch) && now.commit == Some(target.clone())
        };
        let files = look_again(reader, By::Pull, arrived, &before, &changes, ran, &within)?;
        Ok(Pulled::Moved {
            commits: distance.behind,
            files,
        })
    }

    /// Pushes the current branch. The first time, the branch then follows the
    /// one on the server.
    pub fn push(&self) -> Result<Pushed, SyncError> {
        let held = self.reader.git.hold(self.reader.path)?;
        let (branch, commit) = on_branch(&self.reader.tracked_status()?)?;
        self.refuse_mirror()?;
        let now_follows = !self.has_upstream(&branch)?;
        let mut args = Args::push_to(&self.remote.name);
        if now_follows {
            args = args.opt("--set-upstream");
        }
        let args = args.same_branch(&branch);
        let before = push_addresses(self.remote_now(&self.reader)?);
        // Asks the push rule, and then starts Git at once.
        let ran = held.run(&args, self.push_options());
        let from = String::from_utf8_lossy(branch.bytes()).into_owned();
        let note = self.after_push(&before, ran, &branch, &commit, &from)?;
        Ok(Pushed {
            branch,
            remote: self.remote.name.clone(),
            now_follows,
            note,
        })
    }

    /// The question to put before the owner after `push` was refused. It holds
    /// for this commit here and that one on the server.
    pub fn ask_to_force(
        &self,
        confirmations: &Confirmations,
        rejected: &Rejected,
    ) -> Result<ToForce, SyncError> {
        self.ask_rule()?;
        let (branch, commit) = on_branch(&self.reader.tracked_status()?)?;
        let now = Rejected {
            remote: self.remote.name.clone(),
            branch,
            commit,
        };
        if now != *rejected {
            return Err(SyncError::PushFirst);
        }
        let force = self.look_at_force()?;
        let remote = self.remote_now(&self.reader)?;
        self.refuse_default(remote.as_ref(), &force.branch)?;
        let description = format!(
            "Replace the branch {} on {:?} with the one here? The server's branch then loses {} commit(s) that are not here. The server's branch is now at {}. Others who work on it keep what they have, but have to bring it onto the new branch by hand. To keep those commits here, first run this in a terminal: git branch 'a-new-name' {}",
            force.branch.shown(),
            self.remote.name,
            force.lost,
            force.seen,
            force.seen
        );
        let action = self.force_action(&force.branch);
        let question = confirmations
            .ask(self.reader.path, action, force.state(), description)
            .map_err(|e| failed(format!("Rook could not make a confirmation: {e}")))?;
        Ok(ToForce {
            seen: force.seen,
            lost: force.lost,
            question,
        })
    }

    /// Replaces the server's branch, only with the token of a question asked
    /// before, and only while the server still has what the owner was told.
    pub fn force_push(
        &self,
        confirmations: &Confirmations,
        token: Option<&str>,
    ) -> Result<Pushed, SyncError> {
        self.ask_rule()?;
        let force = self.look_at_force()?;
        self.refuse_mirror()?;
        let name = &self.remote.name;
        let args = Args::push_to(name).lease(&force.branch, &force.seen, &force.commit);
        let remote = self.remote_now(&self.reader)?;
        // The server's default can be another one since the question.
        self.refuse_default(remote.as_ref(), &force.branch)?;
        let before = push_addresses(remote);
        let ran = self.reader.git.change_confirmed(
            self.reader.path,
            confirmations,
            token,
            &self.force_action(&force.branch),
            |_| match self.look_at_force() {
                // The lease was made from `force`, so that must still hold.
                Ok(now) if now == force => Ok(now.state()),
                Ok(_) => Ok(State::new(&[])),
                Err(SyncError::Git(e)) => Err(e),
                Err(_) => Ok(State::new(&[])),
            },
            &args,
            self.push_options(),
        );
        let from = &force.commit;
        let note = self.after_push(&before, ran, &force.branch, &force.commit, from)?;
        Ok(Pushed {
            branch: force.branch,
            remote: self.remote.name.clone(),
            now_follows: false,
            note,
        })
    }

    /// The push rule's answer now, so that a force-push gives the same reason
    /// as a push. The runner asks again straight before Git starts.
    fn ask_rule(&self) -> Result<(), SyncError> {
        let reader = &self.reader;
        let within = Deadline::new(REMOTES_LIMIT, reader.cancel.cloned());
        let push = Write::Push {
            side: self.side,
            remote: &self.remote.name,
        };
        let answer = self.rule.check(reader.git, reader.path, push, &within);
        if reader.cancel.is_some_and(Cancel::is_cancelled) {
            return Err(GitError::Cancelled.into());
        }
        Ok(answer.map_err(GitError::PushRefused)?)
    }

    fn force_action(&self, branch: &Name) -> Action {
        Action {
            kind: Dangerous::ForcePush,
            // The branch in hex: two names can look the same.
            target: format!("{} {}", hex(branch.bytes()), self.remote.name),
        }
    }

    fn look_at_force(&self) -> Result<Force, SyncError> {
        let (branch, commit) = on_branch(&self.reader.tracked_status()?)?;
        let seen = self.seen(&branch)?.ok_or(SyncError::FetchFirst)?;
        let lost = distance(&self.reader, &commit, &seen)?.behind;
        if lost == 0 {
            // A normal push would do, unless the server has something newer.
            return Err(SyncError::FetchFirst);
        }
        Ok(Force {
            branch,
            commit,
            seen,
            lost,
        })
    }

    /// Refuses unless the server that a push reaches says now that another
    /// branch is its default. What a fetch once stored can be out of date.
    /// `remote` comes from `remote_now`.
    fn refuse_default(&self, remote: Option<&Remote>, branch: &Name) -> Result<(), SyncError> {
        let name = &self.remote.name;
        if !remote.is_some_and(Remote::pushes_where_it_fetches) {
            return Err(SyncError::PushesElsewhere(name.clone()));
        }
        let within = Deadline::new(ASK_LIMIT, self.reader.cancel.cloned());
        let default = default_branch_now(self.reader.git, self.reader.path, name, &within)
            .ok_or(SyncError::DefaultUnknown)?;
        if is_protected(&String::from_utf8_lossy(branch.bytes()), Some(&default)) {
            return Err(SyncError::DefaultBranch);
        }
        Ok(())
    }

    /// The server's branch of this name, as of the last fetch or push.
    pub(super) fn seen(&self, branch: &Name) -> Result<Option<String>, GitError> {
        seen_on(&self.reader, &self.remote.name, branch)
    }

    /// Whether the branch follows any branch already. Rook leaves that as it is.
    fn has_upstream(&self, branch: &Name) -> Result<bool, GitError> {
        let key = format!("branch.{}.merge", String::from_utf8_lossy(branch.bytes()));
        let pairs = self.reader.settings(r"^branch\..+\.merge$")?;
        Ok(pairs.iter().any(|(k, _)| *k == key))
    }

    /// With this setting, `git push` means every branch and tag, forced, and
    /// deletes what is not here.
    fn refuse_mirror(&self) -> Result<(), SyncError> {
        let key = format!("remote.{}.mirror", self.remote.name);
        if self.is_set(r"^remote\..+\.mirror$", &key)? {
            return Err(SyncError::Setting(key));
        }
        Ok(())
    }

    /// Whether `key`, one of the settings that match, is there and not `false`.
    fn is_set(&self, pattern: &'static str, key: &str) -> Result<bool, GitError> {
        let pairs = self.reader.settings(pattern)?;
        let last = pairs.iter().rev().find(|(k, _)| k == key);
        Ok(last.is_some_and(|(_, value)| value != "false"))
    }

    fn push_options(&self) -> Options<'a> {
        Options {
            time_limit: SERVER_LIMIT,
            cancel: self.reader.cancel.cloned(),
            push_rule: Some((self.rule, self.side)),
            hooks: true,
            ..Options::default()
        }
    }

    /// The remote as it is set up now. None when it is gone, or when Git would
    /// push to a group of this name instead.
    fn remote_now(&self, reader: &Reader<'_>) -> Result<Option<Remote>, GitError> {
        let within = Deadline::new(REMOTES_LIMIT, reader.cancel.cloned());
        let remotes = hosts::remotes(reader.git, reader.path, &within)?;
        let mut remotes = remotes.into_iter().filter(|r| !r.is_group);
        Ok(remotes.find(|r| r.name == self.remote.name))
    }

    /// Reads how a push ended. The rule looked right before Git started, but
    /// Git reads the settings itself, so Rook looks once more: a change in
    /// between must not go unnoticed. `from` is what Git calls the side here.
    fn after_push(
        &self,
        before: &[Address],
        ran: Result<Output, GitError>,
        branch: &Name,
        commit: &str,
        from: &str,
    ) -> Result<Option<String>, SyncError> {
        match &ran {
            Ok(_) | Err(GitError::Failed { .. } | GitError::Stopped { .. }) => {}
            Err(e @ (GitError::LeftLock | GitError::Start(_))) => {
                return Err(SyncError::MayHaveArrived(e.to_string()));
            }
            // Rook refused, and Git never started.
            Err(e) => return Err(e.clone().into()),
        }
        // Without the owner's stop, which may just have ended the push.
        let reader = Reader::new(self.reader.git, self.reader.path);
        let now = self.remote_now(&reader).map(push_addresses);
        if now.ok().as_deref() != Some(before) {
            return Err(SyncError::AddressesChanged(self.remote.name.clone()));
        }
        match ran {
            Ok(output) => {
                let note = shown(&output.stderr);
                Ok((!note.is_empty()).then_some(note))
            }
            Err(GitError::Failed { code, message }) => Err(match refusal(&message, from, branch) {
                Some(Refusal::Behind) => SyncError::Rejected(Rejected {
                    remote: self.remote.name.clone(),
                    branch: branch.clone(),
                    commit: commit.into(),
                }),
                Some(Refusal::Moved) => SyncError::Moved,
                Some(Refusal::ByServer) => SyncError::ServerRefused(shown(&message)),
                Some(Refusal::Here) => SyncError::NotPushed(shown(&message)),
                None => without_an_answer(code, message),
            }),
            Err(e) => Err(SyncError::MayHaveArrived(shown(&e.to_string()))),
        }
    }
}

/// For a repository with remotes on both hosts: the commits of `branch` that
/// Forgejo has and GitHub lacks, and the reverse. The screen passes the default
/// branch, which is what `promote` brings to GitHub. None when one of the two
/// has no such remote or no such branch, as of the last fetch from each.
pub fn between_hosts(
    reader: &Reader<'_>,
    rule: &Rule,
    branch: &Name,
) -> Result<Option<Between>, GitError> {
    let within = Deadline::new(REMOTES_LIMIT, reader.cancel.cloned());
    let on = |side| -> Result<Option<String>, GitError> {
        match rule.remote_of(reader.git, reader.path, side, &within)? {
            Some(remote) => seen_on(reader, &remote.name, branch),
            None => Ok(None),
        }
    };
    let (Some(forgejo), Some(github)) = (on(Side::Forgejo)?, on(Side::GitHub)?) else {
        return Ok(None);
    };
    let distance = distance(reader, &forgejo, &github)?;
    Ok(Some(Between {
        only_forgejo: distance.ahead,
        only_github: distance.behind,
    }))
}

fn seen_on(reader: &Reader<'_>, remote: &str, branch: &Name) -> Result<Option<String>, GitError> {
    let folder = format!("refs/remotes/{remote}/");
    commit_at(
        reader,
        &Name::new(&[folder.as_bytes(), branch.bytes()].concat()),
    )
}

/// Everything a push to this remote reaches.
fn push_addresses(remote: Option<Remote>) -> Vec<Address> {
    remote.map_or(Vec::new(), |r| r.push_targets().cloned().collect())
}

/// The current branch and its commit.
fn on_branch(status: &Status) -> Result<(Name, String), SyncError> {
    let branch = status.branch.clone().ok_or(SyncError::NoBranch)?;
    let commit = status.commit.clone().ok_or(SyncError::NoCommits)?;
    Ok((branch, commit))
}

/// Commits that only `here` has, and only `there`. As they are stored:
/// `refs/replace` could make two sides look like one line.
pub(super) fn distance(reader: &Reader<'_>, here: &str, there: &str) -> Result<Distance, GitError> {
    let args = Args::new("rev-list")
        .opt("--left-right")
        .opt("--count")
        .name(format!("{here}...{there}"))
        .opt("--");
    let answer = text(&reader.stored().read_line(&args)?)?;
    let counts = answer.split_once('\t');
    let (ahead, behind) = counts.ok_or_else(|| odd("count"))?;
    let number = |count: &str| count.parse().map_err(|_| odd("count"));
    Ok(Distance {
        ahead: number(ahead)?,
        behind: number(behind)?,
    })
}

/// Why a branch was not pushed although the server was reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refusal {
    /// The server has commits that are not here.
    Behind,
    /// The lease did not hold.
    Moved,
    ByServer,
    /// Git or the owner's `pre-push` hook.
    Here,
}

/// Git's last word when a branch was refused, or a hook here failed.
const NOT_PUSHED: &str = "error: failed to push some refs to";

/// Reads Git's own line about the branch, such as
/// ` ! [rejected]        topic -> topic (fetch first)`. What the server writes
/// has `remote: ` before it, so it can't stand in for that line. Git writes the
/// line after the `pre-push` hook has ended, so the last one counts, and
/// `NOT_PUSHED` follows it once. If it follows twice, the line is from a push
/// inside a hook, such as to a mirror, and the hook then failed.
fn refusal(message: &str, from: &str, branch: &Name) -> Option<Refusal> {
    let lines: Vec<&str> = message.split(['\n', '\r']).map(str::trim_start).collect();
    let at = lines.iter().rposition(|line| line.starts_with("! ["))?;
    let after = lines[at + 1..].iter();
    if after.filter(|line| line.starts_with(NOT_PUSHED)).count() != 1 {
        return None;
    }
    let line = lines[at].strip_prefix("! [")?;
    let (what, rest) = line.split_once(']')?;
    let names = format!("{from} -> {}", String::from_utf8_lossy(branch.bytes()));
    let reason = rest.trim_start().strip_prefix(&names)?;
    if !reason.is_empty() && !reason.starts_with(' ') {
        return None;
    }
    if what.starts_with("remote ") {
        return Some(Refusal::ByServer);
    }
    Some(match reason.trim() {
        "(non-fast-forward)" | "(fetch first)" => Refusal::Behind,
        "(stale info)" => Refusal::Moved,
        _ => Refusal::Here,
    })
}

/// A push that failed without Git's line about the branch.
fn without_an_answer(code: Option<i32>, message: String) -> SyncError {
    let lower = message.to_lowercase();
    let says = |parts: &[&str]| parts.iter().any(|part| lower.contains(part));
    let has_ended = message.contains(NOT_PUSHED);
    // With `NOT_PUSHED`, a hook that failed may have written anything before
    // it, also the words of `explain`. So only Git's own words count then.
    let is_lost = says(&[
        "the remote end hung up unexpectedly",
        "unexpected disconnect while reading sideband packet",
    ]) || !has_ended
        && says(&["connection reset", "closed by remote host", "broken pipe"]);
    // Git writes these when it never got through to the repository.
    let never_began = says(&[
        "could not read from remote repository",
        "unable to access '",
    ]);
    let was_lost = is_lost && !never_began;
    if has_ended && !was_lost {
        return SyncError::NotPushed(shown(&message));
    }
    match explain(classify(code, message)) {
        SyncError::Offline(message) | SyncError::Failed(message) if was_lost => {
            SyncError::MayHaveArrived(message)
        }
        error => error,
    }
}

/// Puts the common failures of a connection into plain words, with Git's own
/// below them.
fn explain(error: GitError) -> SyncError {
    let GitError::Failed { message, .. } = error else {
        return error.into();
    };
    let lower = message.to_lowercase();
    let says = |parts: &[&str]| parts.iter().any(|part| lower.contains(part));
    // GitHub's "Permission to <repository> denied to <user>".
    let is_denied = lower.lines().any(|line| {
        let rest = line.split_once("permission to ");
        rest.is_some_and(|(_, rest)| rest.contains(" denied to "))
    });
    let has_no_access = is_denied
        || says(&[
            // Not of a file here, which has no such words.
            "permission denied (",
            "user permission denied",
            // Forgejo, over SSH.
            "is not authorized to",
            "authentication failed",
            "repository not found",
            "cannot find repository",
            "' not found",
            "does not appear to be a git repository",
            "returned error: 401",
            "returned error: 403",
        ]);
    let message = shown(&message);
    // SSH's own reason comes before Git's "Could not read from remote
    // repository", which it says for every failure.
    if says(&[
        "could not resolve host",
        "name resolution",
        "connection refused",
        "connection reset",
        "timed out",
        "no route to host",
        "network is unreachable",
        "failed to connect",
        "couldn't connect",
        "could not connect",
    ]) {
        SyncError::Offline(message)
    } else if has_no_access {
        SyncError::NoAccess(message)
    } else {
        SyncError::Failed(message)
    }
}

/// What Git, a hook or the server wrote, safe to show.
fn shown(message: &str) -> String {
    let lines = message.split(['\n', '\r']).map(str::trim_end);
    let lines = lines.filter(|line| !line.is_empty());
    lines
        .map(|line| plain(line, true))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests;
