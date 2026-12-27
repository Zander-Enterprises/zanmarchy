//! The owner's rule, Forgejo first and never straight to GitHub, in one
//! place. `Rule::check` decides for every push and every pull request change.
//! The runner refuses any push that does not bring a `Rule`, and asks it under
//! the repository's lock, just before Git starts. See docs/rook-git.md.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use super::forgejo::{self, Answer, Failure, Trouble};
use super::hosts::{self, Address, Host, Remote, Urls, is_github};
use super::remember::Store;
use super::run::{Deadline, Git, GitError};
use crate::chat::folders::project_of_folder;

/// The two hosts the screen switches between.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Forgejo,
    GitHub,
}

impl Side {
    pub(super) fn word(self) -> &'static str {
        match self {
            Side::Forgejo => "forgejo",
            Side::GitHub => "github",
        }
    }
}

/// Which host a repository belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostKind {
    /// A remote leads to Forgejo, or Forgejo has a repository of this name.
    ForgejoFirst,
    /// A remote leads to GitHub, and Forgejo answered that it has none.
    GitHubOnly,
    /// "On neither Forgejo nor GitHub": only on this PC, or on a third host.
    Neither,
    Unknown(Why),
}

/// Why Rook can't tell which host a repository belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// No lookup has ever succeeded, so Rook does not know Forgejo's address.
    NeverReached,
    NoAnswer(String),
    /// A remote leads somewhere Rook can't follow.
    Unidentified {
        remote: String,
        address: Box<Address>,
    },
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Why::NeverReached => write!(
                f,
                "Rook has not reached Forgejo yet, so it does not know its address: check that `forgejo-api GET repos/search` works in a terminal"
            ),
            Why::NoAnswer(why) => write!(
                f,
                "Rook cannot tell whether Forgejo has a copy of this repository ({why})"
            ),
            Why::Unidentified { remote, address } => write!(
                f,
                "Rook cannot tell where the remote {remote:?} leads, because of {address}: {}",
                address.unclear()
            ),
        }
    }
}

/// One host's side of a repository, for showing. It allows nothing: `check`
/// decides again at every write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outlook {
    /// The remote this side uses.
    pub remote: Option<String>,
    /// What the rule says about a push to it, by what is known now.
    pub push: Result<(), No>,
}

/// Everything the screen's frame shows for one repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub kind: HostKind,
    /// `Neither`, and a remote leads to a third host: not only on this PC.
    pub on_third_host: bool,
    pub forgejo: Outlook,
    pub github: Outlook,
    /// Forgejo-first, but `origin` leads to GitHub: what to do.
    pub origin_warning: Option<String>,
    /// The addresses on GitHub that the owner has yet to confirm, one per line.
    pub to_confirm: Option<String>,
}

/// The steps that turn a clone of GitHub into a clone of Forgejo.
pub const CONVERT: &str = concat!(
    "To make `origin` Forgejo, run these in a terminal in this repository: ",
    "`git remote rename origin github`, ",
    "`git remote set-url --push github DISABLED`, ",
    "`git remote add origin <its address on Forgejo>` and `git fetch origin`. ",
    "If it already has a `github` remote, run ",
    "`git remote set-url origin <its address on Forgejo>` ",
    "in place of the rename and the add.",
);

/// How to find a setting that a refusal names.
const FIND_SETTING: &str =
    "`git config --show-origin --list` in a terminal shows which file a setting is in";

/// Something that changes a host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write<'a> {
    /// `side` is the one the owner chose; the remote is that side's.
    Push { side: Side, remote: &'a str },
    /// Opening, changing or merging a pull request.
    PullRequest(Side),
}

/// A refusal, with its reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum No {
    /// A push that did not go through the rule: a mistake in Rook's code.
    NotAsked,
    /// Git would not show the repository's remotes.
    CannotRead(String),
    NoSuchRemote(String),
    /// A setting `remotes.<name>` has the name of the remote.
    Group(String),
    /// GitHub gets a Forgejo-first repository only from `promote`.
    ForgejoFirst {
        /// No remote leads to Forgejo; it has a repository with the name of
        /// the folder or of a remote's repository.
        by_name: bool,
        needs_conversion: bool,
    },
    /// Forgejo-first, and one setting would take the push to GitHub as well.
    LeadsToGitHub {
        remote: String,
        address: Box<Address>,
    },
    /// One of the remote's push or LFS addresses is not on `side`, the only
    /// host it may be on.
    WrongHost {
        remote: String,
        address: Box<Address>,
        side: Side,
    },
    /// One of them can't be followed.
    Unidentified {
        remote: String,
        address: Box<Address>,
    },
    NotOnForgejo,
    NoForgejoRemote,
    NoGitHubRemote,
    /// GitHub only, and not the remote the GitHub side uses.
    NotTheGitHubRemote {
        remote: String,
        github: String,
    },
    /// GitHub only, and the owner has not confirmed it for this repository.
    NotConfirmed,
    /// The owner confirmed other addresses than the repository has now.
    ConfirmedAnother,
    /// The push was checked for other addresses than the rule reads now.
    ChangedRemote,
    /// On neither Forgejo nor GitHub.
    Neither,
    Unknown(Why),
    /// The owner's confirmation could not be kept.
    NotSaved(String),
}

impl fmt::Display for No {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            No::NotAsked => write!(f, "This push did not go through Rook's push rule."),
            No::CannotRead(why) => {
                write!(f, "Rook could not check where this repository leads: {why}")
            }
            No::NoSuchRemote(remote) => write!(f, "This repository has no remote {remote:?}."),
            No::Group(remote) => write!(
                f,
                "The setting `remotes.{remote}` makes a group with the name of the remote {remote:?}, and Git would push to the group instead: remove or rename that setting ({FIND_SETTING})."
            ),
            No::ForgejoFirst {
                by_name,
                needs_conversion,
            } => {
                f.write_str(if *by_name {
                    "Forgejo has a repository with the name of this folder or of the repository in a remote's address, and GitHub is only updated from there with `promote`. If that is another repository, rename what has its name: this folder, or the repository on its host and then the address in its remote."
                } else {
                    "This repository is on Forgejo, and GitHub is only updated from there with `promote`."
                })?;
                match (*needs_conversion, *by_name) {
                    (false, _) => Ok(()),
                    (true, false) => write!(f, " {CONVERT}"),
                    (true, true) => write!(f, " Only if it is this repository: {CONVERT}"),
                }
            }
            No::LeadsToGitHub { remote, address } => write!(
                f,
                "This repository is on Forgejo, and GitHub is only updated from there with `promote`, but a push to {remote:?} would reach {address}: {}",
                remedy(address)
            ),
            No::WrongHost {
                remote,
                address,
                side: Side::Forgejo,
            } => write!(
                f,
                "A push to {remote:?} would reach {address}, which is not the Forgejo that Rook knows: {}",
                if address.lfs || address.rewritten {
                    remedy(address)
                } else {
                    "use the address Forgejo shows for this repository.".into()
                }
            ),
            No::WrongHost {
                remote,
                address,
                side: Side::GitHub,
            } => write!(
                f,
                "A push to {remote:?} would reach {address}, which is not GitHub: {}",
                remedy(address)
            ),
            No::Unidentified { remote, address } => write!(
                f,
                "Rook cannot tell where a push to {remote:?} would go, because of {address}: {}.",
                address.unclear()
            ),
            No::NotOnForgejo => write!(f, "This repository is not on Forgejo."),
            No::NoForgejoRemote => write!(f, "This copy has no Forgejo remote."),
            No::NoGitHubRemote => write!(f, "This copy has no GitHub remote."),
            No::NotTheGitHubRemote { remote, github } => write!(
                f,
                "Rook pushes this repository only to {github:?}, not to {remote:?}."
            ),
            No::NotConfirmed => write!(
                f,
                "Confirm once that this repository is on GitHub only and has no copy on Forgejo."
            ),
            No::ConfirmedAnother => write!(
                f,
                "The address of this repository on GitHub is not the one you were asked about. Close the question and start again."
            ),
            No::ChangedRemote => write!(
                f,
                "The remote's addresses changed while Rook checked them, so nothing was pushed."
            ),
            No::Neither => write!(
                f,
                "This repository is on neither Forgejo nor GitHub, and Rook pushes only to those."
            ),
            No::Unknown(why) => write!(f, "{why}."),
            No::NotSaved(why) => write!(f, "Rook could not save your confirmation: {why}."),
        }
    }
}

/// What to do about an address a push must not reach.
fn remedy(address: &Address) -> String {
    let remove: String = if address.in_lfsconfig {
        // `git config --list` does not show what is in that file.
        "remove it from `.lfsconfig` and commit that".into()
    } else if address.rewritten {
        format!("remove that setting ({FIND_SETTING})")
    } else {
        format!("remove it from that setting ({FIND_SETTING})")
    };
    let lfs = if address.lfs {
        " This applies even if the repository has no large files yet."
    } else {
        ""
    };
    format!("{remove}.{lfs}")
}

/// What the rule says when it does not refuse.
enum Verdict {
    /// For a push, to these addresses.
    Allowed(Urls),
    /// Only once the owner confirms "GitHub only" for these addresses.
    IfConfirmed(String),
}

impl Verdict {
    /// The answer for a write that starts now, without a question.
    fn now(self) -> Result<Urls, No> {
        match self {
            Verdict::Allowed(urls) => Ok(urls),
            Verdict::IfConfirmed(_) => Err(No::NotConfirmed),
        }
    }
}

/// Rook holds one (in Tauri's state), next to its one `Git`.
pub struct Rule {
    pub store: Store,
    /// Forgejo's latest answer since Rook started, or why there is none.
    answer: Mutex<Result<Answer, Failure>>,
}

impl Rule {
    /// `file` is `remember::path` of the data folder. The screen must call
    /// `refresh` right after.
    pub fn open(file: PathBuf) -> Rule {
        let not_asked = Failure::new(Trouble::NotAsked, "Rook has not asked it yet");
        Rule {
            store: Store::open(file),
            answer: Mutex::new(Err(not_asked)),
        }
    }

    /// Asks Forgejo for its repositories and remembers its address. After a
    /// failure nothing counts as "GitHub only" until it answers again. A stop
    /// by the owner says nothing about Forgejo, so what was known stays.
    pub fn refresh(&self, git: &Git, within: &Deadline) -> Result<Answer, Failure> {
        let answer = forgejo::ask(git, within);
        let is_kind = |answer: &Result<Answer, Failure>, kind| {
            answer.as_ref().is_err_and(|failure| failure.kind == kind)
        };
        let mut known = self.answer();
        if !is_kind(&answer, Trouble::Stopped) || is_kind(&known, Trouble::NotAsked) {
            *known = answer.clone();
        }
        drop(known);
        let answer = answer?;
        self.store
            .update(|memory| memory.forgejo_hosts = answer.hosts.clone())
            .map_err(|e| {
                let why = format!("Forgejo answered, but its address could not be saved: {e}");
                Failure::new(Trouble::NotSaved, why)
            })?;
        Ok(answer)
    }

    /// Whether Rook has ever reached Forgejo, and why there is no answer from
    /// it now.
    pub fn forgejo(&self) -> (bool, Option<Failure>) {
        let is_known = !self.forgejo_hosts().is_empty();
        (is_known, self.answer().as_ref().err().cloned())
    }

    /// The words for "no answer", with the reason if it is another than that
    /// Forgejo can't be reached. The caller ends the sentence.
    pub(super) fn no_answer(&self) -> String {
        let words = "Forgejo gave no answer";
        match self.forgejo() {
            (_, Some(failure)) if failure.kind != Trouble::NoAnswer => {
                format!("{words}: {}", failure.why.trim_end_matches('.'))
            }
            _ => words.into(),
        }
    }

    /// Whether the owner has confirmed that this repository, with the addresses
    /// it has now, is only on GitHub. It says nothing of what Forgejo has now.
    pub(super) fn is_confirmed(
        &self,
        git: &Git,
        repo: &Path,
        within: &Deadline,
    ) -> Result<bool, GitError> {
        let remotes = hosts::remotes(git, repo, within)?;
        let write = Write::PullRequest(Side::GitHub);
        let verdict = self.decide(
            repo,
            &HostKind::GitHubOnly,
            &remotes,
            &self.forgejo_hosts(),
            write,
        );
        Ok(matches!(verdict, Ok(Verdict::Allowed(_))))
    }

    /// Sorts one repository by what is known now, without asking Forgejo, and
    /// says what each host's side can do with it.
    pub fn look(&self, git: &Git, repo: &Path, within: &Deadline) -> Result<Look, GitError> {
        let remotes = hosts::remotes(git, repo, within)?;
        let answer = self.answer().clone();
        let forgejo = self.forgejo_hosts();
        let kind = self.sort_and_drop_confirmation(repo, &remotes, &forgejo, &answer)?;
        let decide = |write: Write<'_>| self.decide(repo, &kind, &remotes, &forgejo, write);
        let push = |side: Side, remote: Option<&Remote>| match (side, &kind, remote) {
            (_, _, Some(remote)) => decide(Write::Push {
                side,
                remote: &remote.name,
            })
            .and_then(Verdict::now),
            (Side::Forgejo, HostKind::ForgejoFirst, None) => Err(No::NoForgejoRemote),
            (Side::GitHub, HostKind::ForgejoFirst, None) => Err(No::NoGitHubRemote),
            (Side::GitHub, HostKind::Unknown(_), None) if !may_be_github(&remotes) => {
                Err(No::NoGitHubRemote)
            }
            (side, _, None) => decide(Write::PullRequest(side)).and_then(Verdict::now),
        };
        let outlook = |side: Side| {
            let remote = side_remote(&remotes, side, &forgejo);
            Outlook {
                remote: remote.map(|r| r.name.clone()),
                push: push(side, remote).map(drop),
            }
        };
        let is_named = |a: &Address| matches!(a.host, Host::Named(_));
        Ok(Look {
            to_confirm: match decide(Write::PullRequest(Side::GitHub)) {
                Ok(Verdict::IfConfirmed(github)) => Some(github),
                _ => None,
            },
            on_third_host: kind == HostKind::Neither
                && remotes.iter().flat_map(Remote::addresses).any(is_named),
            forgejo: outlook(Side::Forgejo),
            github: outlook(Side::GitHub),
            origin_warning: (kind == HostKind::ForgejoFirst)
                .then(|| origin_warning(&remotes, &forgejo))
                .flatten(),
            kind,
        })
    }

    /// The remote that one side of the host switcher fetches from and pushes
    /// to, by what is known now. It allows nothing: `check` does.
    pub(super) fn remote_of(
        &self,
        git: &Git,
        repo: &Path,
        side: Side,
        within: &Deadline,
    ) -> Result<Option<Remote>, GitError> {
        let remotes = hosts::remotes(git, repo, within)?;
        let forgejo = self.forgejo_hosts();
        Ok(side_remote(&remotes, side, &forgejo).cloned())
    }

    /// What the rule says about a write to a repository of this kind. `check`
    /// goes by it, and `look` shows it.
    fn decide(
        &self,
        repo: &Path,
        kind: &HostKind,
        remotes: &[Remote],
        forgejo: &BTreeSet<String>,
        write: Write<'_>,
    ) -> Result<Verdict, No> {
        match kind {
            HostKind::ForgejoFirst => {
                check_forgejo_first(remotes, forgejo, write)?;
                Ok(Verdict::Allowed(push_urls(remotes, write)))
            }
            HostKind::GitHubOnly => {
                let github = identity(check_github_only(remotes, write)?);
                if self.store.now().github_only.get(&key(repo)) == Some(&github) {
                    Ok(Verdict::Allowed(push_urls(remotes, write)))
                } else {
                    Ok(Verdict::IfConfirmed(github))
                }
            }
            HostKind::Neither => Err(No::Neither),
            HostKind::Unknown(why) => Err(No::Unknown(why.clone())),
        }
    }

    /// The one question every push and every pull request change must ask.
    /// It reads the remotes again each time. For a repository no remote ties
    /// to Forgejo, it also asks Forgejo again, so an old answer never lets a
    /// push through. All of it ends with `within`, in a refusal.
    pub fn check(
        &self,
        git: &Git,
        repo: &Path,
        write: Write<'_>,
        within: &Deadline,
    ) -> Result<(), No> {
        self.check_for_push(git, repo, write, within).map(drop)
    }

    /// `check`, with the addresses that the answer is for.
    pub(super) fn check_for_push(
        &self,
        git: &Git,
        repo: &Path,
        write: Write<'_>,
        within: &Deadline,
    ) -> Result<Urls, No> {
        self.judge(git, repo, write, within)?.now()
    }

    /// The owner confirmed, once for this repository, that Forgejo has no
    /// copy. Refused unless Forgejo says so too, now, and the repository still
    /// has the addresses the owner was `asked` about (`Look::to_confirm`).
    pub fn confirm_github_only(
        &self,
        git: &Git,
        repo: &Path,
        asked: &str,
        within: &Deadline,
    ) -> Result<(), No> {
        let github = match self.judge(git, repo, Write::PullRequest(Side::GitHub), within)? {
            Verdict::Allowed(_) => return Ok(()),
            Verdict::IfConfirmed(github) => github,
        };
        if github != asked {
            return Err(No::ConfirmedAnother);
        }
        let key = key(repo);
        self.store
            .update(|memory| {
                memory.github_only.insert(key.clone(), github);
            })
            .map_err(|e| {
                // Not kept, so it must not count until Rook closes either.
                let _ = self.store.update(|memory| {
                    memory.github_only.remove(&key);
                });
                No::NotSaved(e.to_string())
            })
    }

    fn judge(
        &self,
        git: &Git,
        repo: &Path,
        write: Write<'_>,
        within: &Deadline,
    ) -> Result<Verdict, No> {
        let cannot_read = |e: GitError| No::CannotRead(e.to_string());
        let read = || hosts::remotes(git, repo, within).map_err(cannot_read);
        let mut remotes = read()?;
        // From here on only this check's own copies count: another caller's
        // older answer may arrive in `self` at any time.
        let mut forgejo = self.forgejo_hosts();
        let not_asked = Failure::new(Trouble::NotAsked, "Rook did not need to ask it");
        let mut answer = Err(not_asked);
        // Also when Rook does not know Forgejo's address yet.
        if !leads_to(&remotes, &forgejo) {
            let new = self.refresh(git, within).map_err(|why| {
                No::Unknown(if self.forgejo_hosts().is_empty() {
                    Why::NeverReached
                } else {
                    Why::NoAnswer(why.to_string())
                })
            })?;
            forgejo = new.hosts.clone();
            answer = Ok(new);
            // The answer may have taken a while, and the settings may have
            // changed meanwhile.
            remotes = read()?;
        }
        let kind = self
            .sort_and_drop_confirmation(repo, &remotes, &forgejo, &answer)
            .map_err(cannot_read)?;
        self.decide(repo, &kind, &remotes, &forgejo, write)
    }

    /// Sorts, and drops the owner's "GitHub only" confirmation as soon as the
    /// repository turns out to be on Forgejo.
    fn sort_and_drop_confirmation(
        &self,
        repo: &Path,
        remotes: &[Remote],
        forgejo: &BTreeSet<String>,
        answer: &Result<Answer, Failure>,
    ) -> Result<HostKind, GitError> {
        let folder = repo
            .canonicalize()
            .map_err(|e| GitError::Start(format!("{}: {e}", repo.display())))?;
        // A chat's worktree is named after its task, so its project's name counts.
        let project = project_of_folder(&folder);
        let folder = project.file_name().unwrap_or_default().to_string_lossy();
        let kind = sort(&folder, remotes, forgejo, answer);
        if kind == HostKind::ForgejoFirst {
            // If saving fails it is still gone from memory, and the next
            // change or sorting saves that.
            let _ = self.store.update(|memory| {
                memory.github_only.remove(&key(repo));
            });
        }
        Ok(kind)
    }

    pub(super) fn forgejo_hosts(&self) -> BTreeSet<String> {
        self.store.now().forgejo_hosts
    }

    fn answer(&self) -> MutexGuard<'_, Result<Answer, Failure>> {
        self.answer.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Sorts a repository. Forgejo-first wins over everything else, so the
/// unusable push address of `github` does not make a correct clone "unknown".
fn sort(
    folder: &str,
    remotes: &[Remote],
    forgejo: &BTreeSet<String>,
    answer: &Result<Answer, Failure>,
) -> HostKind {
    if forgejo.is_empty() {
        return HostKind::Unknown(Why::NeverReached);
    }
    if leads_to(remotes, forgejo) {
        return HostKind::ForgejoFirst;
    }
    let answer = match answer {
        Ok(answer) => answer,
        Err(why) => return HostKind::Unknown(Why::NoAnswer(why.to_string())),
    };
    let addresses = || remotes.iter().flat_map(Remote::addresses);
    // Not the LFS addresses: those end in `/info/lfs`, not in a name.
    let same_name = addresses()
        .filter(|a| !a.lfs)
        .filter_map(|a| a.repo_name.as_ref())
        .any(|name| answer.names.contains(name));
    if same_name || answer.names.contains(&folder.to_lowercase()) {
        return HostKind::ForgejoFirst;
    }
    // Without a name, "Forgejo has none of that name" was never answered.
    let is_unclear =
        |a: &&Address| matches!(a.host, Host::Unidentified(_)) || (!a.lfs && a.repo_name.is_none());
    let unclear = remotes
        .iter()
        .find_map(|r| Some((r, r.addresses().find(is_unclear)?)));
    if let Some((remote, address)) = unclear {
        return HostKind::Unknown(Why::Unidentified {
            remote: remote.name.clone(),
            address: Box::new(address.clone()),
        });
    }
    if addresses().any(Address::is_github) {
        HostKind::GitHubOnly
    } else {
        HostKind::Neither
    }
}

fn leads_to(remotes: &[Remote], forgejo: &BTreeSet<String>) -> bool {
    remotes
        .iter()
        .flat_map(Remote::addresses)
        .any(|a| is_on(a, forgejo))
}

fn is_on(address: &Address, forgejo: &BTreeSet<String>) -> bool {
    matches!(&address.host, Host::Named(host) if forgejo.contains(host))
}

/// The remote the GitHub side uses: the one called `github`, else an `origin`,
/// if it leads to GitHub. Never `upstream` or any other.
fn github_remote(remotes: &[Remote]) -> Option<&Remote> {
    ["github", "origin"].iter().find_map(|name| {
        remotes
            .iter()
            .find(|r| r.name == *name && r.fetches_from_github())
    })
}

/// Whether a remote the GitHub side could use leads somewhere Rook can't
/// follow, so that "no GitHub remote" may be untrue.
fn may_be_github(remotes: &[Remote]) -> bool {
    remotes
        .iter()
        .filter(|r| r.name == "github" || r.name == "origin")
        .filter_map(|r| r.fetch.first())
        .any(|a| matches!(a.host, Host::Unidentified(_)))
}

/// The remote the Forgejo side uses: `origin` if it fetches from there, or else
/// the first that does. Not one that only pushes there: its fetches would show
/// another host's commits as Forgejo's.
fn forgejo_remote<'a>(remotes: &'a [Remote], forgejo: &BTreeSet<String>) -> Option<&'a Remote> {
    let is_there = |r: &&Remote| r.fetch.first().is_some_and(|a| is_on(a, forgejo));
    let origin = remotes.iter().find(|r| r.name == "origin" && is_there(r));
    origin.or_else(|| remotes.iter().find(is_there))
}

/// The one remote a side fetches from and pushes to.
fn side_remote<'a>(
    remotes: &'a [Remote],
    side: Side,
    forgejo: &BTreeSet<String>,
) -> Option<&'a Remote> {
    match side {
        Side::Forgejo => forgejo_remote(remotes, forgejo),
        Side::GitHub => github_remote(remotes),
    }
}

/// What to do about an `origin` that leads to GitHub, for a repository that is
/// on Forgejo.
fn origin_warning(remotes: &[Remote], forgejo: &BTreeSet<String>) -> Option<String> {
    let needs_conversion = origin_is_github(remotes);
    let origin = remotes.iter().find(|r| r.name == "origin")?;
    let target = origin.push_targets().find(|a| a.is_github());
    if !needs_conversion && target.is_none() {
        return None;
    }
    // Only the name ties it to Forgejo. The steps alone could point `origin`
    // at a stranger's repository.
    if !leads_to(remotes, forgejo) {
        let no = No::ForgejoFirst {
            by_name: true,
            needs_conversion,
        };
        return Some(no.to_string());
    }
    if needs_conversion {
        return Some(CONVERT.into());
    }
    let no = No::LeadsToGitHub {
        remote: origin.name.clone(),
        address: Box::new(target?.clone()),
    };
    Some(no.to_string())
}

/// The clone was made from GitHub, so `CONVERT` is the way out.
fn origin_is_github(remotes: &[Remote]) -> bool {
    remotes
        .iter()
        .any(|r| r.name == "origin" && r.fetches_from_github())
}

/// The remote a push names, unless Git would take the name for a group.
fn find<'a>(remotes: &'a [Remote], name: &str) -> Result<&'a Remote, No> {
    let remote = remotes
        .iter()
        .find(|r| r.name == name)
        .ok_or_else(|| No::NoSuchRemote(name.into()))?;
    if remote.is_group {
        return Err(No::Group(name.into()));
    }
    Ok(remote)
}

fn push_urls(remotes: &[Remote], write: Write<'_>) -> Urls {
    let Write::Push { remote, .. } = write else {
        return Urls(Vec::new());
    };
    let remote = remotes.iter().find(|r| r.name == remote);
    remote.map_or(Urls(Vec::new()), |r| r.push_urls.clone())
}

fn check_forgejo_first(
    remotes: &[Remote],
    forgejo: &BTreeSet<String>,
    write: Write<'_>,
) -> Result<(), No> {
    let by_name = !leads_to(remotes, forgejo);
    let needs_conversion = origin_is_github(remotes);
    let downstream = |needs_conversion| No::ForgejoFirst {
        by_name,
        needs_conversion,
    };
    let remote = match write {
        Write::PullRequest(Side::Forgejo) => return Ok(()),
        Write::PullRequest(Side::GitHub) => return Err(downstream(needs_conversion)),
        // This side only reads, wherever its remote pushes to. Unless only the
        // name ties it to Forgejo, `Look::origin_warning` alone has the steps.
        Write::Push {
            side: Side::GitHub, ..
        } => return Err(downstream(by_name && needs_conversion)),
        Write::Push {
            side: Side::Forgejo,
            remote,
        } => find(remotes, remote)?,
    };
    let downstream = downstream(needs_conversion);
    let on_forgejo = |host: &str| forgejo.contains(host) && !is_github(host);
    let Err(no) = all_targets(remote, Side::Forgejo, on_forgejo) else {
        return Ok(());
    };
    // The more useful reason, also for the `github` remote whose push address
    // is unusable on purpose.
    Err(match remote.push_targets().find(|a| a.is_github()) {
        _ if remote.fetches_from_github() => downstream,
        Some(_) if by_name => downstream,
        Some(address) => No::LeadsToGitHub {
            remote: remote.name.clone(),
            address: Box::new(address.clone()),
        },
        None => no,
    })
}

/// The GitHub remote, when this write goes there and nowhere else.
fn check_github_only<'a>(remotes: &'a [Remote], write: Write<'_>) -> Result<&'a Remote, No> {
    let (Write::PullRequest(side) | Write::Push { side, .. }) = write;
    if side == Side::Forgejo {
        return Err(No::NotOnForgejo);
    }
    let github = github_remote(remotes).ok_or(No::NoGitHubRemote)?;
    if let Write::Push { remote, .. } = write {
        let remote = find(remotes, remote)?;
        if remote.name != github.name {
            return Err(No::NotTheGitHubRemote {
                remote: remote.name.clone(),
                github: github.name.clone(),
            });
        }
        all_targets(remote, Side::GitHub, is_github)?;
    }
    Ok(github)
}

/// Git pushes to every push address, so one wrong address refuses the push.
/// `allowed` says which hosts are `side`.
fn all_targets(remote: &Remote, side: Side, allowed: impl Fn(&str) -> bool) -> Result<(), No> {
    for target in remote.push_targets() {
        let (remote, address) = (remote.name.clone(), Box::new(target.clone()));
        match &target.host {
            Host::Named(host) if allowed(host) => {}
            Host::Unidentified(_) => return Err(No::Unidentified { remote, address }),
            Host::Named(_) | Host::Local => {
                return Err(No::WrongHost {
                    remote,
                    address,
                    side,
                });
            }
        }
    }
    Ok(())
}

/// What a confirmation is kept under: the folder, by its real path.
fn key(repo: &Path) -> String {
    let real = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
    real.to_string_lossy().into_owned()
}

/// What a confirmation is for: these addresses on GitHub. Another repository
/// put in the same folder later must be confirmed again.
fn identity(github: &Remote) -> String {
    let shown: Vec<&str> = github.addresses().map(|a| a.shown.as_str()).collect();
    shown.join("\n")
}

#[cfg(test)]
mod tests;
