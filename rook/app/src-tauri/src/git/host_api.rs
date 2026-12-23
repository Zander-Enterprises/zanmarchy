//! The one way Rook asks Forgejo or GitHub anything: `forgejo-api` or `gh`,
//! started for a single `GET`. They keep the sign-ins. Rook never asks them
//! for a token and never starts a sign-in. What went wrong is read here once,
//! as a kind and a status; nobody decides anything by its text.

use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

use super::forgejo::Trouble;
use super::rule::Side;
use super::run::{Deadline, Git, GitError, Options};

/// `forgejo-api` gives `curl` 30 seconds per call.
const LIMIT: Duration = Duration::from_secs(40);

/// How much of one answer is read. A longer one is cut, and so is no JSON.
const ANSWER_BYTES: u64 = 32 * 1024 * 1024;

/// Everything the programs get but the path. The method is fixed, so nothing
/// asked through here can change anything.
const FORGEJO_READ: [&str; 1] = ["GET"];

/// Without `--hostname`, `GH_HOST` could name another server.
const GITHUB_READ: [&str; 5] = ["api", "--hostname", "github.com", "--method", "GET"];

/// Why a host gave no answer.
#[derive(Debug)]
pub(super) struct NoAnswer {
    pub kind: Trouble,
    /// The HTTP status, if the host answered with an error.
    pub status: Option<u16>,
    /// For the owner. Part of it can come from the server.
    pub why: String,
}

/// Reads one path of the API of `side`.
pub(super) fn get(
    git: &Git,
    side: Side,
    path: &str,
    within: &Deadline,
) -> Result<Vec<u8>, NoAnswer> {
    let read: &[&str] = match side {
        Side::Forgejo => &FORGEJO_READ,
        Side::GitHub => &GITHUB_READ,
    };
    let args: Vec<&OsStr> = read.iter().chain([&path]).map(OsStr::new).collect();
    let options = Options {
        keep: Some(ANSWER_BYTES),
        ..within.options(LIMIT)
    };
    let out = git.helper(program(side), &args, Path::new("/"), options);
    out.map(|out| out.stdout)
        .map_err(|e| NoAnswer::new(side, &e))
}

/// How `gh` is set up to clone on this PC: over SSH, or else over HTTPS, its
/// default. It reads `gh`'s own setting and asks GitHub nothing.
pub(super) fn github_clones_over_ssh(git: &Git, within: &Deadline) -> Result<bool, NoAnswer> {
    let args = ["config", "get", "git_protocol", "--host", "github.com"].map(OsStr::new);
    let options = within.options(LIMIT);
    let out = git.helper(program(Side::GitHub), &args, Path::new("/"), options);
    out.map(|out| out.stdout.trim_ascii() == b"ssh")
        .map_err(|e| NoAnswer::new(Side::GitHub, &e))
}

pub(super) fn host_name(side: Side) -> &'static str {
    match side {
        Side::Forgejo => "Forgejo",
        Side::GitHub => "GitHub",
    }
}

fn program(side: Side) -> &'static str {
    match side {
        Side::Forgejo => "forgejo-api",
        Side::GitHub => "gh",
    }
}

impl NoAnswer {
    fn new(side: Side, error: &GitError) -> NoAnswer {
        let (host, program, reason) = (host_name(side), program(side), reason(error));
        let status = match error {
            GitError::Failed { message, .. } => status(message),
            _ => None,
        };
        let kind = kind(side, error, status);
        let why = match (kind, status) {
            (Trouble::Stopped, _) => reason,
            (Trouble::NotInstalled, _) => format!("Rook can't run `{program}`: {reason}"),
            (Trouble::NotSetUp, _) => format!("`{program}` is not set up: {reason}"),
            (Trouble::NotSignedIn, Some(status)) => {
                format!("{host} refused the sign-in of `{program}` (HTTP {status})")
            }
            (Trouble::NotSignedIn, None) => format!("`{program}` is not signed in to {host}"),
            (Trouble::BadAnswer, _) => format!("{host} answered with an error: {reason}"),
            _ => format!("{host} did not answer: {reason}"),
        };
        NoAnswer { kind, status, why }
    }
}

/// `forgejo-api` ends with 2 when its address or token is missing, `gh` with 4
/// when it has no sign-in.
fn kind(side: Side, error: &GitError, status: Option<u16>) -> Trouble {
    match (error, status, side) {
        (GitError::Cancelled, ..) => Trouble::Stopped,
        (GitError::Start(_), ..) => Trouble::NotInstalled,
        (GitError::Failed { code: Some(2), .. }, _, Side::Forgejo) => Trouble::NotSetUp,
        (GitError::Failed { code: Some(4), .. }, _, Side::GitHub) => Trouble::NotSignedIn,
        // GitHub's 403 is mostly a limit on requests.
        (_, Some(401), _) | (_, Some(403), Side::Forgejo) => Trouble::NotSignedIn,
        (_, Some(_), _) => Trouble::BadAnswer,
        _ => Trouble::NoAnswer,
    }
}

/// The status in `forgejo-api: HTTP 404`, `gh: Not Found (HTTP 404)` or
/// `gh: HTTP 502`.
fn status(message: &str) -> Option<u16> {
    let (_, rest) = message.rsplit_once("HTTP ")?;
    rest.get(..3)?.parse().ok()
}

/// The first line of what went wrong, without "Git failed", since this is
/// not Git.
fn reason(error: &GitError) -> String {
    match error {
        GitError::Failed { message, code } => message
            .lines()
            .find(|l| !l.trim().is_empty())
            .map(|l| l.trim().to_string())
            .unwrap_or_else(|| match code {
                Some(code) => format!("it ended with code {code} and no message"),
                None => "it was stopped from outside".into(),
            }),
        GitError::TimedOut => "it took too long".into(),
        GitError::Start(why) => why.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_ending_has_its_own_meaning() {
        let failed = |code, message: &str| GitError::Failed {
            code: Some(code),
            message: message.into(),
        };
        let start = || GitError::Start("it is not installed".into());
        for (side, error, kind, status) in [
            (Side::Forgejo, start(), Trouble::NotInstalled, None),
            (
                Side::Forgejo,
                failed(2, "forgejo-api: no token"),
                Trouble::NotSetUp,
                None,
            ),
            (
                Side::Forgejo,
                failed(1, "forgejo-api: HTTP 401"),
                Trouble::NotSignedIn,
                Some(401),
            ),
            (
                Side::Forgejo,
                failed(1, "forgejo-api: HTTP 403"),
                Trouble::NotSignedIn,
                Some(403),
            ),
            (
                Side::Forgejo,
                failed(1, "forgejo-api: HTTP 502"),
                Trouble::BadAnswer,
                Some(502),
            ),
            (
                Side::Forgejo,
                failed(7, "cannot connect"),
                Trouble::NoAnswer,
                None,
            ),
            (Side::Forgejo, GitError::Cancelled, Trouble::Stopped, None),
            (Side::GitHub, start(), Trouble::NotInstalled, None),
            (
                Side::GitHub,
                failed(4, "To get started"),
                Trouble::NotSignedIn,
                None,
            ),
            (
                Side::GitHub,
                failed(1, "gh: Bad credentials (HTTP 401)\nTry again"),
                Trouble::NotSignedIn,
                Some(401),
            ),
            (
                Side::GitHub,
                failed(1, "gh: API rate limit exceeded (HTTP 403)"),
                Trouble::BadAnswer,
                Some(403),
            ),
            (
                Side::GitHub,
                failed(1, "gh: HTTP 502"),
                Trouble::BadAnswer,
                Some(502),
            ),
            (
                Side::GitHub,
                failed(1, "malformed HTTP response"),
                Trouble::NoAnswer,
                None,
            ),
            (Side::GitHub, failed(1, ""), Trouble::NoAnswer, None),
            (Side::GitHub, GitError::TimedOut, Trouble::NoAnswer, None),
            (Side::GitHub, GitError::Cancelled, Trouble::Stopped, None),
        ] {
            let no = NoAnswer::new(side, &error);
            assert_eq!((no.kind, no.status), (kind, status), "{error:?}");
        }
    }
}
