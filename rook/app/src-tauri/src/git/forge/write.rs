//! The writes to a host: opening and merging a pull request. Both go out
//! through `Forge::send`, which asks the push rule first.

use std::path::Path;

use serde_json::{Value, json};

use super::super::host_api::{self, Unwritten, host_name};
use super::super::rule::{No, Rule, Side, Write};
use super::super::run::{Deadline, Git, GitError};
use super::{CommitId, Forge, Method, Pull, RepoName, answer};

/// Why nothing was written, or why nobody knows.
pub(super) enum NotDone {
    /// The push rule said no.
    Rule(No),
    /// The folder's remote leads to another repository by now.
    Moved,
    /// The host has something else by now than the owner was shown.
    Changed(String),
    /// It never reached the host.
    NotSent(String),
    /// The host said no, with its reason.
    Refused(String),
    /// Nothing says whether it was done.
    Unanswered(String),
}

/// A repository in a folder of this PC and the one on the host that it was
/// read to lead to.
pub(super) struct Target<'a> {
    pub(super) rule: &'a Rule,
    pub(super) folder: &'a Path,
    pub(super) repo: &'a RepoName,
}

/// A new pull request, as the owner typed it. The branches are Git's names.
pub(super) struct NewPull<'a> {
    pub(super) source: &'a str,
    pub(super) target: &'a str,
    pub(super) title: &'a str,
    pub(super) description: &'a str,
}

/// The repository on `side` that the folder's remote leads to now.
pub(super) fn repo_on(
    git: &Git,
    rule: &Rule,
    folder: &Path,
    side: Side,
    within: &Deadline,
) -> Result<Option<RepoName>, GitError> {
    let remote = rule.remote_of(git, folder, side, within)?;
    Ok(remote.and_then(|remote| RepoName::of(side, &remote.fetch[0])))
}

impl Forge<'_> {
    pub(super) fn open_pull(&self, at: &Target<'_>, new: &NewPull<'_>) -> Result<Pull, NotDone> {
        let body = json!({
            "title": new.title,
            "body": new.description,
            "head": new.source,
            "base": new.target,
        });
        let path = format!("repos/{}/pulls", at.repo);
        let answer = self.send(at, "POST", &path, &body, &|| Ok(()))?;
        let answer = serde_json::from_slice::<Value>(&answer).ok();
        let pull = answer.and_then(|answer| answer::pull(&answer, self.side).ok());
        pull.ok_or_else(|| NotDone::Unanswered("its answer can't be read".into()))
    }

    /// Merges pull request `number` only while its branch is at `commit`. It
    /// never overrides a protection, waits for checks or deletes the branch.
    /// The host compares only the commit, so the pull request is read once more
    /// just before, and `still_so` says why it is not to be merged.
    pub(super) fn merge_pull(
        &self,
        at: &Target<'_>,
        number: u64,
        method: Method,
        commit: &CommitId,
        still_so: &dyn Fn(&Pull) -> Result<(), String>,
    ) -> Result<(), NotDone> {
        let path = format!("repos/{}/pulls/{number}/merge", at.repo);
        let last_look = || {
            let now = self.pull(at.repo, number);
            let now = now.map_err(|why| NotDone::NotSent(why.to_string()))?;
            still_so(&now).map_err(NotDone::Changed)
        };
        if self.side == Side::Forgejo {
            let body = json!({
                "Do": method.word(),
                "head_commit_id": commit.as_str(),
                "force_merge": false,
                "merge_when_checks_succeed": false,
                "delete_branch_after_merge": false,
            });
            let sent = self.send(at, "POST", &path, &body, &last_look);
            return sent.map(drop);
        }
        let body = json!({ "sha": commit.as_str(), "merge_method": method.word() });
        let answer = self.send(at, "PUT", &path, &body, &last_look)?;
        let answer = serde_json::from_slice::<Value>(&answer).ok();
        if answer.is_some_and(|answer| answer["merged"] == true) {
            return Ok(());
        }
        let why = "its answer does not say that it merged".into();
        Err(NotDone::Unanswered(why))
    }

    /// The push rule is asked here, straight before the change goes out, and
    /// the remote is read again: both may differ from when the owner was asked.
    /// `last_look` is what comes after them, last of all.
    fn send(
        &self,
        at: &Target<'_>,
        verb: &'static str,
        path: &str,
        body: &Value,
        last_look: &dyn Fn() -> Result<(), NotDone>,
    ) -> Result<Vec<u8>, NotDone> {
        let write = Write::PullRequest(self.side);
        at.rule
            .check(self.git, at.folder, write, self.within)
            .map_err(NotDone::Rule)?;
        let now = repo_on(self.git, at.rule, at.folder, self.side, self.within);
        let now = now.map_err(|why| NotDone::NotSent(why.to_string()))?;
        if now.as_ref() != Some(at.repo) {
            return Err(NotDone::Moved);
        }
        last_look()?;
        let body = body.to_string().into_bytes();
        let sent = host_api::send(self.git, self.side, verb, path, body, self.within);
        sent.map_err(|no| match no {
            Unwritten::NotSent(why) => NotDone::NotSent(why),
            Unwritten::Unanswered(why) => NotDone::Unanswered(why),
            Unwritten::Refused { status, answer } => {
                let host = host_name(self.side);
                let reason = answer::reason(&answer);
                let reason = reason
                    .map(|reason| format!(": {reason}"))
                    .unwrap_or_default();
                NotDone::Refused(format!("{host} refused it (HTTP {status}){reason}"))
            }
        })
    }
}

impl Method {
    /// The hosts' word for it, the same on both.
    pub(super) fn word(self) -> &'static str {
        match self {
            Method::Merge => "merge",
            Method::Squash => "squash",
            Method::Rebase => "rebase",
            Method::RebaseMerge => "rebase-merge",
            Method::FastForward => "fast-forward-only",
        }
    }
}
