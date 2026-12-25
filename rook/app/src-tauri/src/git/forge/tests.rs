//! Both hosts, with stand-ins for `forgejo-api` and `gh`. The answers have the
//! shape of real ones, with made-up names.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::super::run::{Cancel, GitError, Options};
use super::super::test_repo::{TestRepo, real_git, script};
use super::super::{forgejo, hosts};
use super::*;

const SIDES: [Side; 2] = [Side::Forgejo, Side::GitHub];
pub(super) const HEAD: &str = "1111111111111111111111111111111111111111";
pub(super) const EARLIER: &str = "2222222222222222222222222222222222222222";

/// Two hosts that know only what a test says, and note each call. Like the
/// real ones they give an empty page after the last. A call that isn't exactly
/// a read ends with 99.
struct Hosts {
    s: TestRepo,
    bin: PathBuf,
    within: Deadline,
}

impl Hosts {
    fn new(name: &str) -> Hosts {
        let mut s = TestRepo::new(name);
        let bin = s.stand_ins();
        let hosts = Hosts {
            s,
            bin,
            within: Deadline::new(Duration::from_secs(60), None),
        };
        for side in SIDES {
            fs::create_dir_all(hosts.folder(side)).unwrap();
            hosts.repair(side);
        }
        hosts
    }

    fn folder(&self, side: Side) -> PathBuf {
        self.s.root.join("answers").join(side.word())
    }

    fn program(&self, side: Side) -> PathBuf {
        self.bin.join(match side {
            Side::Forgejo => "forgejo-api",
            Side::GitHub => "gh",
        })
    }

    fn repair(&self, side: Side) {
        let (read, path) = match side {
            Side::Forgejo => ("GET $2", "$2"),
            Side::GitHub => ("api --hostname github.com --method GET $6", "$6"),
        };
        let folder = self.folder(side);
        let body = format!(
            r#"echo "$*" >> '{folder}.calls'
[ "$*" = "{read}" ] || exit 99
file='{folder}'/$(printf %s "{path}" | tr '/?&=' '____')
if [ -f "$file" ]; then cat "$file"; exit; fi
case "{path}" in
*page=1) echo 'HTTP 404' >&2; exit 1 ;;
repos/search*page=*) echo '{{"ok":true,"data":[]}}' ;;
*/status*page=*) echo '{{"sha":"","statuses":null,"total_count":0}}' ;;
*/check-runs*page=*) echo '{{"check_runs":[],"total_count":0}}' ;;
*page=*) echo '[]' ;;
*) echo 'HTTP 404' >&2; exit 1 ;;
esac"#,
            folder = folder.display(),
        );
        script(&self.program(side), &body);
    }

    fn say(&self, side: Side, question: Question<'_>, page: usize, answer: &Value) {
        let file = question.path(side, page).replace(['/', '?', '&', '='], "_");
        fs::write(self.folder(side).join(file), answer.to_string()).unwrap();
    }

    fn calls(&self, side: Side) -> Vec<String> {
        let file = format!("{}.calls", self.folder(side).display());
        let calls = fs::read_to_string(file).unwrap_or_default();
        calls.lines().map(String::from).collect()
    }

    fn forge(&self, side: Side) -> Forge<'_> {
        Forge::new(&self.s.git, side, &self.within)
    }
}

fn repo() -> RepoName {
    RepoName::parse("someone/thing").unwrap()
}

fn commit(id: &str) -> CommitId {
    CommitId::parse(id).unwrap()
}

fn web(side: Side) -> &'static str {
    match side {
        Side::Forgejo => "https://forge.example.com/git",
        Side::GitHub => "https://github.com",
    }
}

/// An open pull request, as the host gives a single one.
pub(super) fn pull_json(side: Side, number: u64) -> Value {
    let folder = match side {
        Side::Forgejo => "pulls",
        Side::GitHub => "pull",
    };
    json!({
        "number": number,
        "title": "Add a thing",
        "body": "Why\r\n\r\nand what",
        "user": { "login": "someone" },
        "state": "open",
        "draft": false,
        "merged": false,
        "merged_at": null,
        "mergeable": true,
        "html_url": format!("{}/someone/thing/{folder}/{number}", web(side)),
        "head": { "ref": "topic", "sha": HEAD, "repo": { "full_name": "someone/thing" } },
        "base": { "ref": "main", "sha": EARLIER, "repo": { "full_name": "someone/thing" } },
    })
}

fn commit_json(id: &str, message: &str) -> Value {
    json!({ "sha": id, "commit": { "message": message, "author": { "name": "Someone" } } })
}

pub(super) fn status_json(side: Side, id: u64, name: &str, word: &str) -> Value {
    let key = match side {
        Side::Forgejo => "status",
        Side::GitHub => "state",
    };
    json!({ "id": id, "context": name, key: word })
}

pub(super) fn statuses_json(statuses: &[Value]) -> Value {
    json!({ "sha": HEAD, "statuses": statuses, "total_count": statuses.len() })
}

pub(super) fn run_json(id: u64, name: &str, status: &str, conclusion: Option<&str>) -> Value {
    json!({
        "id": id, "name": name, "head_sha": HEAD, "status": status, "conclusion": conclusion,
    })
}

pub(super) fn runs_json(runs: &[Value]) -> Value {
    json!({ "check_runs": runs, "total_count": runs.len() })
}

#[test]
fn a_hosts_reason_is_read_from_either_shape_and_cut() {
    let say = |from: Value| answer::reason(from.to_string().as_bytes());
    let errors = json!(["a", { "message": "b" }, { "code": "c" }]);
    let both = say(json!({ "message": "No", "errors": errors }));
    assert_eq!(both.as_deref(), Some("No: a: b"));
    assert_eq!(say(json!({})), None);
    assert_eq!(answer::reason(b"<html>"), None);
    let long = say(json!({ "message": "x".repeat(400) })).unwrap();
    assert_eq!(long.chars().count(), 300);
}

#[test]
fn the_same_pull_request_looks_the_same_from_either_host() {
    let hosts = Hosts::new("forge-same");
    let (repo, head) = (repo(), commit(HEAD));
    let seen = SIDES.map(|side| {
        let forge = hosts.forge(side);
        let single = pull_json(side, 7);
        let mut listed = single.clone();
        let mut commits = [
            commit_json(HEAD, "Two\n\nmore"),
            commit_json(EARLIER, "One"),
        ];
        if side == Side::GitHub {
            // Its lists lack these, and have the oldest commit first.
            listed.as_object_mut().unwrap().remove("merged");
            listed.as_object_mut().unwrap().remove("mergeable");
            commits.reverse();
        }
        hosts.say(side, Question::Pull(&repo, 7), 1, &single);
        let open = Question::Pulls(&repo, Which::Open);
        hosts.say(side, open, 1, &json!([listed]));
        let question = Question::PullCommits(&repo, 7);
        hosts.say(side, question, 1, &json!(commits));
        // GitHub has two places for checks.
        let (statuses, runs) = match side {
            Side::Forgejo => (
                vec![
                    status_json(side, 1, "build", "success"),
                    status_json(side, 2, "lint", "skipped"),
                ],
                vec![],
            ),
            Side::GitHub => (
                vec![status_json(side, 1, "build", "success")],
                vec![run_json(1, "lint", "completed", Some("skipped"))],
            ),
        };
        let question = Question::Statuses(&repo, &head);
        hosts.say(side, question, 1, &statuses_json(&statuses));
        let question = Question::CheckRuns(&repo, &head);
        hosts.say(side, question, 1, &runs_json(&runs));

        let mut pull = forge.pull(&repo, 7).unwrap();
        let mut list = forge.pulls(&repo, Which::Open).unwrap();
        for pull in list.items.iter_mut().chain([&mut pull]) {
            let page = pull.page.take().unwrap();
            assert!(page.starts_with(web(side)), "{page}");
        }
        let commits = forge.commits(&repo, &pull).unwrap();
        let checks = forge.checks(&repo, &head).unwrap();
        // Only Forgejo's lists say it.
        list.items[0].mergeable = None;
        (pull, list, commits, checks)
    });
    assert_eq!(seen[0], seen[1]);

    let (pull, list, commits, checks) = &seen[0];
    assert_eq!(pull.head, Some(head.clone()));
    assert_eq!(pull.description.text, "Why\n\nand what");
    assert_eq!((pull.mergeable, pull.from_fork), (Some(true), false));
    assert!(list.whole && list.items.len() == 1);
    let titles: Vec<_> = commits.items.iter().map(|c| &*c.title.text).collect();
    assert_eq!(titles, ["Two", "One"]);
    assert_eq!((&checks.commit, checks.overall), (&head, Overall::Passed));
}

#[test]
fn a_repository_looks_the_same_from_either_host() {
    let hosts = Hosts::new("forge-repositories");
    for side in SIDES {
        let host = web(side).trim_start_matches("https://");
        let ssh = match side {
            Side::Forgejo => "ssh://git@forge.example.com:2222/someone/thing.git",
            Side::GitHub => "git@github.com:someone/thing.git",
        };
        let one = json!({
            "full_name": "someone/thing", "description": null, "private": true,
            "ssh_url": ssh, "clone_url": format!("https://{host}/someone/thing.git"),
        });
        // Addresses that lead to another repository, or hold a password.
        let odd = json!({
            "full_name": "someone/odd", "description": "x\u{202e}y", "private": false,
            "ssh_url": ssh, "clone_url": format!("https://me:pass@{host}/someone/odd.git"),
        });
        let list = json!([one, odd]);
        let answer = match side {
            Side::Forgejo => json!({ "ok": true, "data": list }),
            Side::GitHub => list,
        };
        hosts.say(side, Question::Repositories, 1, &answer);
        let found = hosts.forge(side).repositories().unwrap();
        assert!(found.whole);
        let [one, odd] = &found.items[..] else {
            panic!("{found:?}");
        };
        assert_eq!((&one.name, one.private), (&repo(), true));
        assert_eq!(one.ssh.as_deref(), Some(ssh));
        assert!(one.https.is_some());
        assert_eq!(odd.description.text, "x\\u{202e}y");
        assert_eq!((&odd.ssh, &odd.https), (&None, &None));
    }
}

#[test]
fn each_state_of_a_program_has_its_message_and_leaves_the_other_host_alone() {
    let hosts = Hosts::new("forge-states");
    let small = json!({ "ok": true, "data": [] });
    hosts.say(Side::Forgejo, Question::Connection, 1, &small);
    let account = json!({ "login": "someone" });
    hosts.say(Side::GitHub, Question::Connection, 1, &account);

    let secret = "s3cret";
    let address = format!("https://me:{secret}@example.com/x?token={secret}");
    let lost = format!("echo 'no route to {address}' >&2; exit 7");
    let lost = lost.as_str();
    for (side, body, kind, next) in [
        (
            Side::Forgejo,
            "echo 'forgejo-api: no token' >&2; exit 2",
            Trouble::NotSetUp,
            "Set up `forgejo-api`",
        ),
        (
            Side::Forgejo,
            "echo 'forgejo-api: HTTP 401' >&2; exit 1",
            Trouble::NotSignedIn,
            "a new token",
        ),
        (Side::Forgejo, lost, Trouble::NoAnswer, "the connection"),
        (
            Side::Forgejo,
            "echo '<html>'",
            Trouble::BadAnswer,
            "not JSON",
        ),
        (Side::Forgejo, "echo '{}'", Trouble::BadAnswer, "`data`"),
        (
            Side::GitHub,
            "echo 'To get started' >&2; exit 4",
            Trouble::NotSignedIn,
            "gh auth login",
        ),
        (
            Side::GitHub,
            "echo 'gh: Bad credentials (HTTP 401)' >&2; exit 1",
            Trouble::NotSignedIn,
            "gh auth login",
        ),
        (
            Side::GitHub,
            "echo 'gh: rate limit exceeded (HTTP 403)' >&2; exit 1",
            Trouble::BadAnswer,
            "rate limit",
        ),
        (Side::GitHub, lost, Trouble::NoAnswer, "the connection"),
        (
            Side::GitHub,
            "echo '<html>'",
            Trouble::BadAnswer,
            "not JSON",
        ),
        (Side::GitHub, "echo '{}'", Trouble::BadAnswer, "`login`"),
    ] {
        script(&hosts.program(side), body);
        let failure = hosts.forge(side).connection().unwrap_err();
        assert_eq!(failure.kind, kind, "{body}");
        assert!(failure.why.contains(next), "{failure:?}");
        assert!(!failure.why.contains(secret), "{failure:?}");
        for other in SIDES.into_iter().filter(|other| *other != side) {
            assert_eq!(hosts.forge(other).connection(), Ok(()), "{body}");
        }
        hosts.repair(side);
        assert_eq!(hosts.forge(side).connection(), Ok(()));
    }
}

#[test]
fn a_missing_program_is_said_with_what_to_do() {
    let s = TestRepo::new("forge-missing");
    // Nothing is on this PATH.
    let git = Git::with_env(real_git(), vec![("PATH".into(), s.root.clone().into())]).unwrap();
    let within = Deadline::new(Duration::from_secs(60), None);
    for (side, next) in [
        (Side::Forgejo, "copy `agents/bin/forgejo-api`"),
        (Side::GitHub, "pacman -S github-cli"),
    ] {
        let failure = Forge::new(&git, side, &within).connection().unwrap_err();
        assert_eq!(failure.kind, Trouble::NotInstalled);
        assert!(failure.why.contains("is not installed"), "{failure:?}");
        assert!(failure.why.contains(next), "{failure:?}");
    }
}

#[test]
fn a_stop_by_the_owner_is_said_without_advice() {
    let hosts = Hosts::new("forge-stopped");
    let cancel = Cancel::new();
    cancel.cancel();
    let within = Deadline::new(Duration::from_secs(60), Some(cancel));
    let stopped = Failure::new(Trouble::Stopped, "Stopped.");
    for side in SIDES {
        script(&hosts.program(side), "exec sleep 50");
        let forge = Forge::new(&hosts.s.git, side, &within);
        assert_eq!(forge.connection(), Err(stopped.clone()));
    }
    assert_eq!(forgejo::ask(&hosts.s.git, &within), Err(stopped));
}

#[test]
fn what_is_not_there_depends_on_the_question() {
    let hosts = Hosts::new("forge-not-there");
    for (side, address) in [
        (Side::Forgejo, "`~/.config/forgejo/url`"),
        (Side::GitHub, "always asks github.com"),
    ] {
        let forge = hosts.forge(side);
        // Nothing was said yet, so the stand-ins give a 404.
        let failures = [
            forge.connection().unwrap_err(),
            forge.repositories().unwrap_err(),
        ];
        for failure in failures {
            assert_eq!(failure.kind, Trouble::BadAnswer);
            assert!(failure.why.contains(address), "{failure:?}");
            assert!(!failure.why.contains("no such"), "{failure:?}");
        }
        let failure = forge.pulls(&repo(), Which::Open).unwrap_err();
        assert!(failure.why.contains("no such repository"), "{failure:?}");

        script(&hosts.program(side), "echo '<html>'");
        let failure = forge.connection().unwrap_err();
        assert!(failure.why.contains("in a browser"), "{failure:?}");
    }
    let body = "echo 'gh: No commit found for SHA: x (HTTP 422)' >&2; exit 1";
    script(&hosts.program(Side::GitHub), body);
    let forge = hosts.forge(Side::GitHub);
    let failure = forge.checks(&repo(), &commit(HEAD)).unwrap_err();
    let expected = format!("GitHub has no commit {HEAD} in someone/thing.");
    assert!(failure.why.starts_with(&expected), "{failure:?}");
    // It means something else for any other question.
    let failure = forge.pulls(&repo(), Which::Open).unwrap_err();
    assert!(failure.why.contains("with an error"), "{failure:?}");
}

#[test]
fn an_unexpected_answer_is_an_error_and_no_empty_list() {
    let hosts = Hosts::new("forge-odd");
    let (repo, head) = (repo(), commit(HEAD));
    let changed = |side, path: &str, value: Value| {
        let mut pull = pull_json(side, 7);
        *pull.pointer_mut(path).unwrap() = value;
        json!([pull])
    };
    for side in SIDES {
        let forge = hosts.forge(side);
        let open = Question::Pulls(&repo, Which::Open);
        for answer in [
            json!(null),
            json!({}),
            json!({ "message": "no" }),
            json!([{}]),
            changed(side, "/state", json!("odd")),
            changed(side, "/number", json!("7")),
            changed(side, "/head/sha", json!("")),
            changed(side, "/head/sha", json!("1111111")),
            changed(side, "/base/repo", json!(null)),
        ] {
            hosts.say(side, open, 1, &answer);
            let failure = forge.pulls(&repo, Which::Open).unwrap_err();
            assert_eq!(failure.kind, Trouble::BadAnswer, "{answer}");
        }
        // The second page fails: what the first one gave is not passed on.
        hosts.say(side, open, 1, &json!([pull_json(side, 7)]));
        hosts.say(side, open, 2, &json!({ "message": "no" }));
        assert!(forge.pulls(&repo, Which::Open).is_err());

        // Not the pull request that was asked for.
        hosts.say(side, Question::Pull(&repo, 8), 1, &pull_json(side, 7));
        assert!(forge.pull(&repo, 8).is_err());

        let question = Question::Statuses(&repo, &head);
        let runs = Question::CheckRuns(&repo, &head);
        hosts.say(side, runs, 1, &runs_json(&[]));
        let mut elsewhere = statuses_json(&[status_json(side, 1, "build", "success")]);
        elsewhere["sha"] = json!(EARLIER);
        for answer in [
            json!({}),
            json!({ "sha": HEAD, "statuses": null, "total_count": 3 }),
            statuses_json(&[status_json(side, 1, "build", "splendid")]),
            elsewhere,
        ] {
            hosts.say(side, question, 1, &answer);
            assert!(forge.checks(&repo, &head).is_err(), "{answer}");
        }

        let failure = forge.pull(&repo, 404).unwrap_err();
        assert!(failure.why.contains("no such repository"), "{failure:?}");
    }
    let question = Question::Statuses(&repo, &head);
    hosts.say(Side::GitHub, question, 1, &statuses_json(&[]));
    let mut elsewhere = run_json(1, "build", "completed", Some("success"));
    elsewhere["head_sha"] = json!(EARLIER);
    for run in [elsewhere, run_json(1, "build", "completed", None)] {
        let runs = Question::CheckRuns(&repo, &head);
        hosts.say(Side::GitHub, runs, 1, &runs_json(&[run]));
        assert!(hosts.forge(Side::GitHub).checks(&repo, &head).is_err());
    }
}

#[test]
fn a_list_is_read_to_its_empty_page_and_says_when_it_is_not_whole() {
    let hosts = Hosts::new("forge-pages");
    let repo = repo();
    let numbers = |list: &List<Pull>| -> Vec<u64> { list.items.iter().map(|p| p.number).collect() };
    for side in SIDES {
        let forge = hosts.forge(side);
        // Pages far shorter than asked for, and one that moved to the next page.
        for (page, some) in [(1, &[9, 8][..]), (2, &[8, 7]), (3, &[6])] {
            let pulls: Vec<_> = some.iter().map(|n| pull_json(side, *n)).collect();
            for which in [Which::Open, Which::Closed] {
                hosts.say(side, Question::Pulls(&repo, which), page, &json!(pulls));
            }
        }
        let open = forge.pulls(&repo, Which::Open).unwrap();
        assert_eq!((numbers(&open), open.whole), (vec![9, 8, 7, 6], true));
        let closed = forge.pulls(&repo, Which::Closed).unwrap();
        assert_eq!((numbers(&closed), closed.whole), (vec![9, 8, 7], false));
    }
    // GitHub stops at this many without a word.
    let commits: Vec<_> = (0..GITHUB_COMMITS)
        .map(|n| commit_json(&format!("{n:040x}"), "x"))
        .collect();
    let question = Question::PullCommits(&repo, 7);
    hosts.say(Side::GitHub, question, 1, &json!(commits));
    let single = pull_json(Side::GitHub, 7);
    hosts.say(Side::GitHub, Question::Pull(&repo, 7), 1, &single);
    let pull = answer::pull(&single, Side::GitHub).unwrap();
    let commits = hosts.forge(Side::GitHub).commits(&repo, &pull).unwrap();
    assert!(!commits.whole);
}

#[test]
fn commits_of_a_pull_request_that_moved_are_refused() {
    let hosts = Hosts::new("forge-moved");
    let repo = repo();
    let later = "3333333333333333333333333333333333333333";
    for side in SIDES {
        let forge = hosts.forge(side);
        let single = Question::Pull(&repo, 7);
        hosts.say(side, single, 1, &pull_json(side, 7));
        let pull = forge.pull(&repo, 7).unwrap();
        let mut moved = pull_json(side, 7);
        moved["head"]["sha"] = json!(later);
        // A push on top, whose list still holds the old head, and a force-push.
        let mut pushed = [commit_json(later, "Two"), commit_json(HEAD, "One")];
        if side == Side::GitHub {
            pushed.reverse();
        }
        let forced = [commit_json(later, "Other")];
        for (commits, holds_head) in [(&pushed[..], true), (&forced, false)] {
            let question = Question::PullCommits(&repo, 7);
            hosts.say(side, question, 1, &json!(commits));
            // The head is still the same, but the list may lag behind it.
            hosts.say(side, single, 1, &pull_json(side, 7));
            let read = forge.commits(&repo, &pull);
            assert_eq!(read.is_ok(), holds_head, "{read:?}");
            hosts.say(side, single, 1, &moved);
            let failure = forge.commits(&repo, &pull).unwrap_err();
            assert!(failure.why.contains("changed meanwhile"), "{failure:?}");
        }
    }
}

#[test]
fn checks_are_never_said_to_be_better_than_what_was_read() {
    let hosts = Hosts::new("forge-checks");
    let (repo, head) = (repo(), commit(HEAD));
    for side in SIDES {
        let forge = hosts.forge(side);
        let question = Question::Statuses(&repo, &head);
        let runs = Question::CheckRuns(&repo, &head);
        hosts.say(side, runs, 1, &runs_json(&[]));
        let none = json!({ "sha": "", "statuses": null, "total_count": 0 });
        hosts.say(side, question, 1, &none);
        let checks = forge.checks(&repo, &head).unwrap();
        assert_eq!(checks.overall, Overall::NoneReported);

        for (words, expected) in [
            (&["success", "success"][..], Overall::Passed),
            (&["success", "pending"], Overall::Running),
            (&["success", "pending", "failure"], Overall::Failed),
            (&["success", "error"], Overall::Failed),
            (&["success", "warning"], Overall::Failed),
        ] {
            let statuses: Vec<_> = (1..)
                .zip(words)
                .map(|(id, word)| status_json(side, id, "x", word))
                .collect();
            let mut answer = statuses_json(&statuses);
            hosts.say(side, question, 1, &answer);
            assert_eq!(forge.checks(&repo, &head).unwrap().overall, expected);

            // The host has more than it listed.
            answer["total_count"] = json!(9);
            hosts.say(side, question, 1, &answer);
            let checks = forge.checks(&repo, &head).unwrap();
            assert!(!checks.checks.whole);
            let expected = match expected {
                Overall::Passed => Overall::Unknown,
                other => other,
            };
            assert_eq!(checks.overall, expected);
        }
    }

    // A check run has a result only once it ended.
    let statuses = Question::Statuses(&repo, &head);
    hosts.say(Side::GitHub, statuses, 1, &statuses_json(&[]));
    for (status, conclusion, expected) in [
        ("queued", None, Overall::Running),
        ("in_progress", None, Overall::Running),
        ("waiting", None, Overall::Running),
        ("requested", None, Overall::Running),
        ("completed", Some("success"), Overall::Passed),
        ("completed", Some("neutral"), Overall::Skipped),
        ("completed", Some("failure"), Overall::Failed),
        ("completed", Some("stale"), Overall::Failed),
        ("completed", Some("startup_failure"), Overall::Failed),
        ("completed", Some("timed_out"), Overall::Failed),
        ("completed", Some("cancelled"), Overall::Failed),
        ("completed", Some("action_required"), Overall::Failed),
    ] {
        let runs = Question::CheckRuns(&repo, &head);
        let answer = runs_json(&[run_json(1, "x", status, conclusion)]);
        hosts.say(Side::GitHub, runs, 1, &answer);
        let checks = hosts.forge(Side::GitHub).checks(&repo, &head).unwrap();
        assert_eq!(checks.overall, expected, "{status} {conclusion:?}");
        assert_eq!(checks.checks.items[0].word, conclusion.unwrap_or(status));
    }
    // GitHub has more runs than it listed.
    let mut answer = runs_json(&[run_json(1, "x", "completed", Some("success"))]);
    answer["total_count"] = json!(2);
    hosts.say(Side::GitHub, Question::CheckRuns(&repo, &head), 1, &answer);
    let checks = hosts.forge(Side::GitHub).checks(&repo, &head).unwrap();
    assert_eq!(checks.overall, Overall::Unknown);
}

#[test]
fn others_texts_are_limited_and_made_harmless() {
    for side in SIDES {
        let mut json = pull_json(side, 7);
        json["title"] = json!(format!("a\nb\u{202e}{}", "é".repeat(1_000)));
        json["body"] = json!("x".repeat(100_000));
        json["head"]["ref"] = json!("--force");
        json["head"]["repo"] = json!(null);
        json["user"] = json!(null);
        json["html_url"] = json!("javascript:alert(1)");
        let pull = answer::pull(&json, side).unwrap();
        assert!(pull.title.text.starts_with("a\\nb\\u{202e}é"));
        assert!(pull.title.cut && pull.title.text.chars().count() == 500);
        assert!(pull.description.cut && pull.description.text.len() == 65_536);
        assert_eq!(pull.source.text, "--force");
        assert!(pull.from_fork);
        assert_eq!((&pull.author, &pull.page), (&None, &None));
    }
    // A page on the other host, or on any host but GitHub's own.
    for (side, page) in [
        (
            Side::GitHub,
            "https://forge.example.com/someone/thing/pull/7",
        ),
        (Side::GitHub, "http://github.com/someone/thing/pull/7"),
        (Side::Forgejo, "https://github.com/someone/thing/pull/7"),
    ] {
        let mut json = pull_json(side, 7);
        json["html_url"] = json!(page);
        assert_eq!(answer::pull(&json, side).unwrap().page, None, "{page}");
    }
}

#[test]
fn a_pull_request_that_is_over_says_how_it_ended() {
    for side in SIDES {
        let mut json = pull_json(side, 7);
        json["state"] = json!("closed");
        json["head"]["sha"] = json!("");
        let pull = answer::pull(&json, side).unwrap();
        assert_eq!((pull.state, &pull.head), (PullState::Closed, &None));
        assert_eq!(pull.mergeable, None);
        // GitHub's lists have the time, but no `merged`.
        json.as_object_mut().unwrap().remove("merged");
        json["merged_at"] = json!("2026-01-01T00:00:00Z");
        let pull = answer::pull(&json, side).unwrap();
        assert_eq!(pull.state, PullState::Merged);
    }
}

/// `Question` is all a `Forge` can ask, and the programs get only a `GET`.
#[test]
fn every_call_only_reads_and_none_asks_for_a_token() {
    let hosts = Hosts::new("forge-reads");
    let (repo, head) = (repo(), commit(HEAD));
    let runs = Question::CheckRuns(&repo, &head);
    hosts.say(Side::GitHub, runs, 1, &runs_json(&[]));
    for side in SIDES {
        let forge = hosts.forge(side);
        let statuses = Question::Statuses(&repo, &head);
        hosts.say(side, statuses, 1, &statuses_json(&[]));
        hosts.say(side, Question::PullCommits(&repo, 7), 1, &json!([]));
        let pull = answer::pull(&pull_json(side, 7), side).unwrap();
        // Whatever they answer, the calls count.
        let _ = forge.connection();
        let _ = forge.repositories();
        let _ = forge.pulls(&repo, Which::Open);
        let _ = forge.pulls(&repo, Which::Closed);
        let _ = forge.pull(&repo, 7);
        let _ = forge.commits(&repo, &pull);
        let _ = forge.checks(&repo, &head);

        let (read, page, mut expected) = match side {
            Side::Forgejo => (
                "GET",
                "limit=50&page=1",
                vec![
                    "repos/search?limit=1&page=1".to_string(),
                    "repos/search?sort=id&order=asc&limit=50&page=1".into(),
                ],
            ),
            Side::GitHub => (
                "api --hostname github.com --method GET",
                "per_page=100&page=1",
                vec![
                    "user".to_string(),
                    "user/repos?sort=full_name&direction=asc&per_page=100&page=1".into(),
                ],
            ),
        };
        let of_repo = [
            format!("pulls?state=open&{page}"),
            format!("pulls?state=closed&{page}"),
            "pulls/7".into(),
            format!("pulls/7/commits?{page}"),
            // Whether it is still at the same commit.
            "pulls/7".into(),
            format!("commits/{HEAD}/status?{page}"),
        ];
        expected.extend(of_repo.map(|path| format!("repos/someone/thing/{path}")));
        if side == Side::GitHub {
            let path = format!("repos/someone/thing/commits/{HEAD}/check-runs?{page}");
            expected.push(path);
        }
        let expected: Vec<_> = expected.iter().map(|p| format!("{read} {p}")).collect();
        assert_eq!(hosts.calls(side), expected);
    }
}

/// With `xtrace`, Bash writes each command with its values to the error text.
#[test]
fn inherited_settings_show_no_token_and_let_gh_do_nothing_else() {
    let mut hosts = Hosts::new("forge-quiet");
    let traces = hosts.s.root.join("traces");
    fs::write(&traces, "set -x\n").unwrap();
    let git = Arc::get_mut(&mut hosts.s.git).unwrap();
    for (name, value) in [
        ("SHELLOPTS", "xtrace"),
        ("BASH_ENV", traces.to_str().unwrap()),
        ("GH_DEBUG", "api"),
        ("GH_FORCE_TTY", "1"),
        ("GH_TELEMETRY", "log"),
    ] {
        git.inherit(name, value);
    }
    // It handles its token as `forgejo-api` does. All of the error text counts,
    // not only the line that is shown.
    let leaks = "#!/usr/bin/env bash
printf 'Authorization: token %s\\n' \"$(printf s3cret)\" >/dev/null
echo 'cannot connect' >&2
exit 7
";
    crate::test_program::write(&hosts.program(Side::Forgejo), leaks);
    let (root, options) = (&hosts.s.root, Options::default());
    let ran = hosts.s.git.helper("forgejo-api", &[], root, options);
    let Err(GitError::Failed { message, .. }) = ran else {
        panic!("{ran:?}");
    };
    assert_eq!(message, "cannot connect\n");
    let failure = hosts.forge(Side::Forgejo).connection().unwrap_err();
    assert!(failure.why.contains("cannot connect"), "{failure:?}");

    let settings = "$GH_DEBUG,$GH_NO_UPDATE_NOTIFIER,$GH_PROMPT_DISABLED,$GH_TELEMETRY";
    let body = format!(
        "[ \"{settings},$GH_FORCE_TTY\" = 0,1,1,false, ] || exit 99\necho '{{\"login\":\"x\"}}'"
    );
    script(&hosts.program(Side::GitHub), &body);
    assert_eq!(hosts.forge(Side::GitHub).connection(), Ok(()));
}

/// Git's own `ssh` gets them, and `ssh -G` must give the same answer.
#[test]
fn ssh_gets_the_same_settings_as_from_git() {
    let mut s = TestRepo::new("forge-ssh");
    let ssh = s.stand_ins().join("ssh");
    script(&ssh, "exec env");
    let git = Arc::get_mut(&mut s.git).unwrap();
    let inherited = [
        ("BASH_ENV", "/none"),
        ("CLICOLOR_FORCE", "1"),
        ("GH_DEBUG", "api"),
    ];
    for (name, value) in inherited {
        git.inherit(name, value);
    }
    let out = s.git.helper("ssh", &[], &s.root, Options::default());
    let env = String::from_utf8(out.unwrap().stdout).unwrap();
    for (name, value) in inherited {
        assert!(
            env.lines().any(|l| l == format!("{name}={value}")),
            "{name}"
        );
    }
    assert!(!env.contains("GH_TELEMETRY"));
}

#[test]
fn only_a_plain_name_is_a_repository() {
    for text in [
        "",
        "a",
        "a/",
        "/b",
        "a/b/c",
        "../b",
        "a/..",
        "a/b?x=1",
        "a/b#c",
        "a b/c",
        "a/%2e",
        "{owner}/b",
    ] {
        assert_eq!(RepoName::parse(text), None, "{text}");
    }
    assert_eq!(repo().name(), "thing");
    let (upper, longer) = ("A".repeat(40), format!("{HEAD}/x"));
    for text in ["", "main", "1111111", upper.as_str(), longer.as_str()] {
        assert_eq!(CommitId::parse(text), None, "{text}");
    }
    assert!(CommitId::parse(&"a".repeat(64)).is_some());
}

/// From the remotes of a real repository, the way the callers get them.
#[test]
fn a_remote_names_its_repository_on_its_own_host_only() {
    let mut s = TestRepo::new("forge-names");
    let bin = s.stand_ins();
    script(&bin.join("ssh"), "echo 'hostname forge.example.com'");
    for (name, url) in [
        ("a", "https://forge.example.com/git/someone/thing.git"),
        ("b", "ssh://git@forge.example.com:2222/someone/thing"),
        ("c", "forge:someone/thing.git"),
        ("d", "https://github.com/someone/thing"),
        ("e", "https://github.com/more/someone/thing"),
        ("f", "https://forge.example.com/thing"),
        ("g", "/srv/someone/thing"),
        ("h", "https://gist.github.com/someone/thing"),
    ] {
        s.config(&format!("[remote \"{name}\"]\n\turl = {url}\n"));
    }
    let within = Deadline::new(Duration::from_secs(60), None);
    let remotes = hosts::remotes(&s.git, &s.repo, &within).unwrap();
    let named: Vec<_> = remotes
        .iter()
        .map(|remote| SIDES.map(|side| RepoName::of(side, &remote.fetch[0]) == Some(repo())))
        .collect();
    let (forgejo, github, neither) = ([true, false], [false, true], [false, false]);
    assert_eq!(
        named,
        [
            forgejo, forgejo, forgejo, github, neither, neither, neither, neither
        ]
    );
}
