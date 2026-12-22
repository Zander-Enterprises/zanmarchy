//! What Forgejo says, through `forgejo-api`: the names of its repositories,
//! and its address, learned from the addresses those repositories give.
//! Rook never opens `forgejo-api`'s own settings and never writes the
//! address into its code. See docs/rook-git.md.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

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

/// Lists every repository Forgejo shows this account, through
/// `repos/search` (`user/repos` may need a permission the token lacks). An
/// error says why there is no answer; "not set up" and "did not answer" are
/// the same here, and neither proves Forgejo has no copy of anything. A list
/// that is cut short is an error too: a name missing from it would look like
/// "Forgejo has none". All pages together get what is left of `within`.
pub fn ask(git: &Git, within: &Deadline) -> Result<Answer, String> {
    let mut answer = Answer::default();
    for page in 1..=MAX_PAGES {
        // Ordered by id, so a repository that changes meanwhile stays on its
        // page. A server may give fewer than `limit` on a full page, so only
        // an empty page ends the list.
        let path = format!("repos/search?limit=50&sort=id&order=asc&page={page}");
        let args: [&OsStr; 2] = ["GET".as_ref(), path.as_ref()];
        let out = git
            .helper("forgejo-api", &args, Path::new("/"), within.options(LIMIT))
            .map_err(|e| format!("Forgejo did not answer: {}", why(&e)))?;
        if read_page(&out.stdout, &mut answer)? > 0 {
            continue;
        }
        if answer.hosts.is_empty() {
            return Err("Forgejo listed no repository, so Rook could not learn its address".into());
        }
        return Ok(answer);
    }
    Err("Forgejo's list of repositories did not end".into())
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
