//! Everything a `Forge` reads from a host, as the path of a `GET`. Only checked
//! names, commits and numbers can go into a path, never a text a server sent.

use super::super::rule::Side;
use super::{CommitId, RepoName, Which};

#[derive(Clone, Copy, Debug)]
pub(super) enum Question<'a> {
    /// A small one, to see whether the host answers.
    Connection,
    Repositories,
    /// One repository, for what it allows.
    Repository(&'a RepoName),
    Pulls(&'a RepoName, Which),
    Pull(&'a RepoName, u64),
    PullCommits(&'a RepoName, u64),
    /// What GitHub's apps report, GitHub Actions among them. Forgejo has none.
    CheckRuns(&'a RepoName, &'a CommitId),
    /// What other services report, and on Forgejo its own Actions too.
    Statuses(&'a RepoName, &'a CommitId),
}

impl Question<'_> {
    /// `page` counts from 1. Those that are no list pass it over.
    pub(super) fn path(self, side: Side, page: usize) -> String {
        let paged = match side {
            Side::Forgejo => format!("limit=50&page={page}"),
            Side::GitHub => format!("per_page=100&page={page}"),
        };
        match (self, side) {
            // `user` may need a permission that Forgejo's token lacks.
            (Question::Connection, Side::Forgejo) => "repos/search?limit=1&page=1".into(),
            (Question::Connection, Side::GitHub) => "user".into(),
            (Question::Repositories, Side::Forgejo) => {
                format!("repos/search?sort=id&order=asc&{paged}")
            }
            (Question::Repositories, Side::GitHub) => {
                format!("user/repos?sort=full_name&direction=asc&{paged}")
            }
            (Question::Repository(repo), _) => format!("repos/{repo}"),
            // Both hosts list the newest first.
            (Question::Pulls(repo, which), _) => {
                let state = match which {
                    Which::Open => "open",
                    Which::Closed => "closed",
                };
                format!("repos/{repo}/pulls?state={state}&{paged}")
            }
            (Question::Pull(repo, number), _) => format!("repos/{repo}/pulls/{number}"),
            (Question::PullCommits(repo, number), _) => {
                format!("repos/{repo}/pulls/{number}/commits?{paged}")
            }
            (Question::CheckRuns(repo, commit), _) => {
                format!("repos/{repo}/commits/{commit}/check-runs?{paged}")
            }
            (Question::Statuses(repo, commit), _) => {
                format!("repos/{repo}/commits/{commit}/status?{paged}")
            }
        }
    }
}
