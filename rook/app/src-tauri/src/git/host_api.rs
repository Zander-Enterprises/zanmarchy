//! The one way Rook talks to the API of Forgejo or GitHub: `forgejo-api` or
//! `gh`, started for a single request. They keep the sign-ins. Rook never asks
//! them for a token and never starts a sign-in. What went wrong is read here
//! once, as a kind and a status; nobody decides anything by its text.

use std::ffi::OsStr;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use super::forgejo::Trouble;
use super::rule::Side;
use super::run::{Deadline, Git, GitError, Options};

/// `forgejo-api` gives `curl` 30 seconds per call.
const LIMIT: Duration = Duration::from_secs(40);

/// How much of one answer is read. A longer one is cut, and so is no JSON.
const ANSWER_BYTES: u64 = 32 * 1024 * 1024;

/// A write gets longer: stopping it early only loses the answer.
const WRITE_LIMIT: Duration = Duration::from_secs(60);

/// Everything `get` gives the programs but the path. The method is fixed, so
/// nothing asked through it can change anything.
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
    let answer = out
        .map(|out| out.stdout)
        .map_err(|e| NoAnswer::new(side, &e));
    if side == Side::GitHub {
        let mut last = GITHUB.lock().unwrap_or_else(PoisonError::into_inner);
        note(&mut last, &answer);
    }
    answer
}

/// What the newest read from GitHub found since Rook started, for the Doctor
/// page, which asks GitHub nothing itself. Forgejo's is kept by the push rule.
static GITHUB: Mutex<Option<Result<(), Trouble>>> = Mutex::new(None);

pub(crate) fn github_last() -> Option<Result<(), Trouble>> {
    *GITHUB.lock().unwrap_or_else(PoisonError::into_inner)
}

/// "Not there" is about the thing asked for, so `gh` works. A stop by the
/// owner says nothing about it.
fn note(last: &mut Option<Result<(), Trouble>>, answer: &Result<Vec<u8>, NoAnswer>) {
    *last = match answer {
        Ok(_) => Some(Ok(())),
        Err(no) if no.status == Some(404) => Some(Ok(())),
        Err(no) if no.kind == Trouble::Stopped => *last,
        Err(no) => Some(Err(no.kind)),
    };
}

/// Why a write has no good answer.
#[derive(Debug)]
pub(super) enum Unwritten {
    /// It never reached the host.
    NotSent(String),
    /// The host said no, with this status and answer.
    Refused { status: u16, answer: Vec<u8> },
    /// Nothing says whether it was done.
    Unanswered(String),
}

/// One change on `side`. Only `Forge::send` calls it, straight after the push
/// rule. The body goes to the program's input: every program on this PC can
/// read another's arguments.
pub(super) fn send(
    git: &Git,
    side: Side,
    method: &'static str,
    path: &str,
    body: Vec<u8>,
    within: &Deadline,
) -> Result<Vec<u8>, Unwritten> {
    if within.is_over() {
        let why = "there was no time left to ask".into();
        return Err(Unwritten::NotSent(why));
    }
    let words: Vec<&str> = match side {
        Side::Forgejo => vec![method, path, "-"],
        Side::GitHub => {
            let github = ["api", "--hostname", "github.com", "--method"];
            [&github[..], &[method, path, "--input", "-"]].concat()
        }
    };
    let args: Vec<&OsStr> = words.into_iter().map(OsStr::new).collect();
    let options = Options {
        keep: Some(ANSWER_BYTES),
        input: Some(body),
        // Both programs end with 1 for a status that is no success, and the
        // reason is then in their output.
        one_is_an_answer: true,
        ..within.options(WRITE_LIMIT)
    };
    match git.helper(program(side), &args, Path::new("/"), options) {
        Ok(out) if !out.is_one => Ok(out.stdout),
        Ok(out) => Err(refusal(&out.stderr, out.stdout)),
        Err(error) => Err(failed_write(side, &error)),
    }
}

/// Only a status that rules the change out is a no. A server's own error, or a
/// timeout on the way, can come after the change was made.
fn refusal(message: &str, answer: Vec<u8>) -> Unwritten {
    match status(message) {
        Some(status @ (300..=407 | 409..=499)) => Unwritten::Refused { status, answer },
        Some(status) => Unwritten::Unanswered(format!("it answered with HTTP {status}")),
        None => Unwritten::Unanswered("the connection ended without an answer".into()),
    }
}

/// For a program that did not end with an HTTP status.
fn failed_write(side: Side, error: &GitError) -> Unwritten {
    match (error, side) {
        (GitError::Failed { code: Some(2), .. }, Side::Forgejo)
        | (GitError::Failed { code: Some(4), .. }, Side::GitHub)
        | (GitError::Start(_), _) => Unwritten::NotSent(NoAnswer::new(side, error).why),
        _ => Unwritten::Unanswered(reason(error)),
    }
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
        GitError::Start(why) | GitError::Unfinished(why) => why.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_repo::TestRepo;
    use super::*;

    #[test]
    fn a_write_with_no_time_left_is_not_started() {
        let mut s = TestRepo::new("write-late");
        s.stand_ins();
        let late = Deadline::new(Duration::ZERO, None);
        let body = Vec::new();
        let sent = send(
            &s.git,
            Side::Forgejo,
            "POST",
            "repos/a/b/pulls",
            body,
            &late,
        );
        assert!(matches!(sent, Err(Unwritten::NotSent(_))), "{sent:?}");
    }

    #[test]
    fn a_write_whose_program_never_started_is_not_sent() {
        let s = TestRepo::new("write-unstarted");
        let git = s.git_alone();
        for side in [Side::Forgejo, Side::GitHub] {
            let within = Deadline::new(LIMIT, None);
            let sent = send(&git, side, "POST", "repos/a/b/pulls", Vec::new(), &within);
            assert!(
                matches!(&sent, Err(Unwritten::NotSent(why)) if why.contains("is not installed")),
                "{sent:?}"
            );
        }
    }

    #[test]
    fn the_newest_github_read_is_kept_for_the_doctor() {
        let failed = |message: &str| GitError::Failed {
            code: Some(1),
            message: message.into(),
        };
        let no = |error| Err(NoAnswer::new(Side::GitHub, &error));
        let mut last = None;
        for (answer, kept) in [
            (no(GitError::Cancelled), None),
            (
                no(failed("gh: Bad credentials (HTTP 401)")),
                Some(Err(Trouble::NotSignedIn)),
            ),
            (no(GitError::Cancelled), Some(Err(Trouble::NotSignedIn))),
            (Ok(Vec::new()), Some(Ok(()))),
            (no(GitError::TimedOut), Some(Err(Trouble::NoAnswer))),
            (no(failed("gh: Not Found (HTTP 404)")), Some(Ok(()))),
        ] {
            note(&mut last, &answer);
            assert_eq!(last, kept);
        }
    }

    #[test]
    fn a_read_from_github_is_noted() {
        let s = TestRepo::new("read-noted");
        let within = Deadline::new(LIMIT, None);
        let _ = get(&s.git_alone(), Side::GitHub, "user", &within);
        // Other tests read too, so only that something was noted is sure.
        assert!(github_last().is_some());
    }

    #[test]
    fn only_a_status_that_rules_the_change_out_is_a_no() {
        let is_no =
            |message: &str| matches!(refusal(message, Vec::new()), Unwritten::Refused { .. });
        for status in [301, 401, 403, 404, 405, 409, 422, 429] {
            assert!(is_no(&format!("forgejo-api: HTTP {status}")), "{status}");
        }
        for status in [200, 408, 500, 502, 504] {
            assert!(!is_no(&format!("gh: HTTP {status}")), "{status}");
        }
        assert!(!is_no("error connecting to api.github.com"));
    }

    #[test]
    fn a_write_that_was_never_sent_is_told_from_a_lost_answer() {
        let failed = |code| GitError::Failed {
            code: Some(code),
            message: "why".into(),
        };
        let is_unsent =
            |side, error: &GitError| matches!(failed_write(side, error), Unwritten::NotSent(_));
        assert!(is_unsent(Side::Forgejo, &failed(2)));
        assert!(is_unsent(Side::GitHub, &failed(4)));
        assert!(is_unsent(Side::Forgejo, &GitError::Start("why".into())));
        // The owner is told the reason itself, and not that it was Git's.
        let lost = failed_write(Side::Forgejo, &GitError::Unfinished("why".into()));
        assert!(
            matches!(&lost, Unwritten::Unanswered(reason) if reason == "why"),
            "{lost:?}"
        );
        for (side, error) in [
            // Each code means this only for its own program.
            (Side::GitHub, failed(2)),
            (Side::Forgejo, failed(4)),
            // `curl`'s timeout.
            (Side::Forgejo, failed(28)),
            (Side::GitHub, GitError::TimedOut),
        ] {
            assert!(!is_unsent(side, &error), "{error:?}");
        }
    }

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
