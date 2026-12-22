//! What Forgejo says, through `forgejo-api`: the names of its repositories,
//! and its address, learned from the addresses those repositories give.
//! Rook never opens `forgejo-api`'s own settings and never writes the
//! address into its code. See docs/rook-git.md.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fmt;
use std::path::Path;
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use super::hosts::{Host, is_github, literal_host};
use super::run::{Deadline, Git, GitError};

/// `forgejo-api` gives `curl` 30 seconds per call.
const LIMIT: Duration = Duration::from_secs(40);

/// A stop for a list that never ends.
const MAX_PAGES: usize = 40;

/// One whole answer from Forgejo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    /// The host names in its repositories' clone and web addresses.
    pub hosts: BTreeSet<String>,
    /// Its repositories' names, in lower case.
    pub names: BTreeSet<String>,
}

/// What kind of thing is wrong, so the screen can say what to do about it.
/// The push rule treats them all the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trouble {
    NotAsked,
    /// `forgejo-api` is missing, or lacks its address or token.
    NotSetUp,
    /// Forgejo refused the token.
    NotSignedIn,
    /// It can't be reached.
    NoAnswer,
    /// It answered, but with an error or with no whole list.
    BadAnswer,
    /// It answered, but Rook could not save its address.
    NotSaved,
}

/// Why there is no answer, for the owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub kind: Trouble,
    pub why: String,
}

impl Failure {
    pub(super) fn new(kind: Trouble, why: impl Into<String>) -> Failure {
        let why = why.into();
        Failure { kind, why }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.why)
    }
}

/// Lists every repository Forgejo shows this account, through
/// `repos/search` (`user/repos` may need a permission the token lacks). An
/// error says why there is no answer; none of them proves that Forgejo has no
/// copy of anything. A list that is cut short is an error too: a name missing
/// from it would look like "Forgejo has none". All pages together get what is
/// left of `within`.
pub fn ask(git: &Git, within: &Deadline) -> Result<Answer, Failure> {
    let bad_answer = |why: String| Failure::new(Trouble::BadAnswer, why);
    let mut answer = Answer::default();
    for page in 1..=MAX_PAGES {
        // Ordered by id, so a repository that changes meanwhile stays on its
        // page. A server may give fewer than `limit` on a full page, so only
        // an empty page ends the list.
        let path = format!("repos/search?limit=50&sort=id&order=asc&page={page}");
        let args: [&OsStr; 2] = ["GET".as_ref(), path.as_ref()];
        let out = git
            .helper("forgejo-api", &args, Path::new("/"), within.options(LIMIT))
            .map_err(|e| {
                let why = format!("Forgejo did not answer: {}", why(&e));
                Failure::new(trouble(&e), why)
            })?;
        if read_page(&out.stdout, &mut answer).map_err(bad_answer)? > 0 {
            continue;
        }
        if answer.hosts.is_empty() {
            let why = "Forgejo listed no repository, so Rook could not learn its address";
            return Err(bad_answer(why.into()));
        }
        return Ok(answer);
    }
    let why = "Forgejo's list of repositories did not end";
    Err(bad_answer(why.into()))
}

/// `forgejo-api` ends with 2 when its address or token is missing, and names
/// the status when Forgejo answers with an error.
fn trouble(error: &GitError) -> Trouble {
    match error {
        GitError::Start(_) | GitError::Failed { code: Some(2), .. } => Trouble::NotSetUp,
        GitError::Failed { message, .. }
            if message.contains("HTTP 401") || message.contains("HTTP 403") =>
        {
            Trouble::NotSignedIn
        }
        GitError::Failed { message, .. } if message.contains("HTTP ") => Trouble::BadAnswer,
        _ => Trouble::NoAnswer,
    }
}

/// Adds one page of `repos/search` to `answer`, and says how many
/// repositories it held.
fn read_page(body: &[u8], answer: &mut Answer) -> Result<usize, String> {
    let value: Value =
        serde_json::from_slice(body).map_err(|_| "Forgejo's answer is not JSON".to_string())?;
    if value.get("ok") == Some(&Value::Bool(false)) {
        return Err("Forgejo said its search failed".into());
    }
    let repos = value
        .get("data")
        .and_then(Value::as_array)
        .ok_or("Forgejo's answer holds no list of repositories")?;
    for repo in repos {
        let text = |key: &str| repo.get(key).and_then(Value::as_str);
        let name = text("name").ok_or("Forgejo listed a repository without a name")?;
        answer.names.insert(name.to_lowercase());
        for key in ["clone_url", "ssh_url", "html_url"] {
            // Whatever a server claims, GitHub is never Forgejo.
            if let Some(Host::Named(host)) = text(key).map(literal_host)
                && !is_github(&host)
            {
                answer.hosts.insert(host);
            }
        }
    }
    Ok(repos.len())
}

/// The first line of what went wrong, without "Git failed", since this is
/// not Git.
fn why(error: &GitError) -> String {
    match error {
        GitError::Failed { message, code } => message
            .lines()
            .find(|l| !l.trim().is_empty())
            .map(|l| l.trim().to_string())
            .unwrap_or_else(|| format!("forgejo-api ended with {code:?}")),
        GitError::TimedOut => "it took too long".into(),
        GitError::Start(why) => why.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_repo::{TestRepo, script};
    use super::*;

    fn page(body: &str) -> Result<Answer, String> {
        let mut answer = Answer::default();
        read_page(body.as_bytes(), &mut answer).map(|_| answer)
    }

    #[test]
    fn names_and_hosts_are_learned_but_never_github() {
        let answer = page(
            r#"{"ok":true,"data":[{"name":"One",
                "clone_url":"https://forge.example.com/o/One.git",
                "ssh_url":"ssh://git@ssh.example.com:2222/o/One.git",
                "html_url":"https://github.com/o/One"}]}"#,
        )
        .unwrap();
        let list = |set: BTreeSet<String>| set.into_iter().collect::<Vec<_>>();
        assert_eq!(list(answer.names), ["one"]);
        assert_eq!(list(answer.hosts), ["forge.example.com", "ssh.example.com"]);
    }

    #[test]
    fn a_broken_answer_is_no_answer() {
        for body in [
            "",
            "<html>",
            "{}",
            r#"{"ok":false,"data":[]}"#,
            r#"{"data":[{"clone_url":"https://forge.example.com/o/r"}]}"#,
        ] {
            assert!(page(body).is_err(), "{body}");
        }
    }

    /// The endings of `forgejo-api`, and one that is not there at all.
    #[test]
    fn the_screen_can_tell_what_is_wrong() {
        let mut s = TestRepo::new("forgejo-trouble");
        let api = s.stand_ins().join("forgejo-api");
        for (body, expected) in [
            (
                "echo 'forgejo-api: no token' >&2; exit 2",
                Trouble::NotSetUp,
            ),
            (
                "echo 'forgejo-api: HTTP 401' >&2; exit 1",
                Trouble::NotSignedIn,
            ),
            (
                "echo 'forgejo-api: HTTP 502' >&2; exit 1",
                Trouble::BadAnswer,
            ),
            ("echo 'cannot connect' >&2; exit 7", Trouble::NoAnswer),
            ("echo '<html>'", Trouble::BadAnswer),
            (r#"echo '{"data":[]}'"#, Trouble::BadAnswer),
        ] {
            script(&api, body);
            let within = Deadline::new(Duration::from_secs(60), None);
            assert_eq!(ask(&s.git, &within).unwrap_err().kind, expected, "{body}");
        }
        let missing = GitError::Start("forgejo-api is not installed".into());
        assert_eq!(trouble(&missing), Trouble::NotSetUp);
    }

    /// A server may cap its pages below the size Rook asks for.
    #[test]
    fn a_short_page_does_not_end_the_list_and_an_endless_list_is_no_answer() {
        let mut s = TestRepo::new("forgejo-pages");
        let api = s.stand_ins().join("forgejo-api");
        let repo =
            r#"echo '{"data":[{"name":"n'$page'","html_url":"https://forge.example.com/o/r"}]}'"#;
        script(
            &api,
            &format!(
                "page=${{2##*page=}}\nif [ \"$page\" -le 3 ]; then {repo}; else echo '{{\"data\":[]}}'; fi"
            ),
        );
        let within = Deadline::new(Duration::from_secs(60), None);
        let names = ask(&s.git, &within).unwrap().names;
        assert_eq!(names.into_iter().collect::<Vec<_>>(), ["n1", "n2", "n3"]);
        script(&api, &format!("page=1\n{repo}"));
        assert!(ask(&s.git, &within).is_err());
    }
}
