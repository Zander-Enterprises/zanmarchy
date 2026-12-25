//! Opening and merging as the page calls them. Stand-ins for `forgejo-api` and
//! `gh` answer from files and note every call; a stand-in `ssh` runs the
//! servers' side on this PC, so nothing uses the network.

use std::ffi::OsStr;
use std::fmt::Debug;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::{App, Listener, RunEvent, WebviewWindow};

use super::super::super::read::hex;
use super::super::super::screen::{self, id_of};
use super::super::super::test_repo::{TestRepo, real_git, script, wait_for};
use super::super::question::Question;
use super::super::tests::{
    EARLIER, HEAD, pull_json, run_json, runs_json, status_json, statuses_json,
};
use super::*;
use crate::tests::{call, main_window};

const FORGE: &str = "ssh://git@forge.example.com:2222/someone/thing";
const HUB: &str = "git@github.com:someone/thing";

/// What a test changes on the host.
type Change = fn(&Room);

/// The repository `mine` on the branch `topic`, which its host has too, with
/// pull request 7 from it into `main`.
struct Room {
    window: WebviewWindow<MockRuntime>,
    _app: App<MockRuntime>,
    id: String,
    repo: PathBuf,
    side: Side,
    s: TestRepo,
}

impl Room {
    /// On `main` with one commit, and no remote.
    fn bare(name: &str, side: Side) -> Room {
        let mut s = TestRepo::new(name);
        let bin = s.stand_ins();
        stand_in_ssh(&s.root, &bin);
        for (program, host) in [("forgejo-api", Side::Forgejo), ("gh", Side::GitHub)] {
            fs::create_dir_all(s.root.join("answers").join(host.word())).unwrap();
            script(&bin.join(program), &stand_in(&s.root, host));
        }
        let projects = s.root.join("home/Documents/Projects");
        fs::create_dir_all(projects.join("mine")).unwrap();
        let repo = projects.join("mine").canonicalize().unwrap();
        let (root, git) = (s.root.clone(), Arc::clone(&s.git));
        let desk = Desk::new(move || Ok(screen::tests::tools(&root, &git)));
        let app = mock_builder()
            .plugin(screen::plugin_with(desk))
            // It holds the window open while something is sent.
            .plugin(crate::git::exchange::plugin())
            .plugin(plugin())
            .invoke_handler(tauri::generate_handler![
                crate::git::screen::git_look,
                crate::git::screen::git_ask_forgejo,
                crate::git::screen::git_confirm_github_only,
                crate::git::closing::git_is_pushing,
                crate::git::forge::view::git_pull_list,
                crate::git::forge::view::git_pull_show,
                crate::git::forge::view::git_pull_checks,
                git_pull_sending,
                git_pull_open,
                git_pull_merge_ask,
                git_pull_merge,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let room = Room {
            window: main_window(&app),
            _app: app,
            id: id_of(&repo),
            repo,
            side,
            s,
        };
        room.git(&["init", "--quiet", "--initial-branch=main"]);
        room.commit("f");
        room
    }

    /// Puts `origin` on the host, with `main` and the new branch `topic`.
    fn publish(&self) {
        let (url, side) = match self.side {
            Side::Forgejo => (FORGE, Side::Forgejo),
            Side::GitHub => (HUB, Side::GitHub),
        };
        self.server(side);
        self.remote("origin", url);
        self.git(&["push", "--quiet", "origin", "main"]);
        self.git(&["switch", "--quiet", "--create", "topic"]);
        self.commit("g");
        self.git(&["push", "--quiet", "origin", "topic"]);
    }

    fn on_forgejo(name: &str) -> Room {
        let room = Room::bare(name, Side::Forgejo);
        room.publish();
        room.call("git_ask_forgejo", json!({})).unwrap();
        room.reset();
        room
    }

    /// GitHub only, with the owner's one-time answer if `is_confirmed`.
    fn on_github(name: &str, is_confirmed: bool) -> Room {
        let room = Room::bare(name, Side::GitHub);
        room.publish();
        room.call("git_ask_forgejo", json!({})).unwrap();
        room.reset();
        if is_confirmed {
            room.confirm_github_only();
        }
        room
    }

    fn confirm_github_only(&self) {
        let view = self.call("git_look", json!({})).unwrap();
        let asked = &view["repositories"][0]["to_confirm"];
        let confirmed = self.call("git_confirm_github_only", json!({ "asked": asked }));
        confirmed.unwrap();
    }

    /// Git itself, since Rook's runner takes no plain `push`.
    fn git<Word: AsRef<OsStr> + Debug>(&self, words: &[Word]) -> String {
        let home = self.s.root.join("home");
        let done = Command::new("git")
            .current_dir(&self.repo)
            .env("HOME", &home)
            .env("GIT_CONFIG_GLOBAL", home.join(".gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("XDG_CONFIG_HOME")
            // Beats every other setting, so no real server can be reached.
            .env("GIT_SSH_COMMAND", self.s.root.join("bin/ssh"))
            .env("GIT_SSH_VARIANT", "ssh")
            .args(words)
            .output()
            .unwrap();
        assert!(done.status.success(), "{words:?}: {done:?}");
        String::from_utf8(done.stdout).unwrap().trim().into()
    }

    fn commit(&self, file: &str) {
        fs::write(self.repo.join(file), "ours\n").unwrap();
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message=ours"]);
    }

    fn server(&self, side: Side) {
        let servers = self.s.root.join("servers").join(side.word());
        let folder = servers.join("someone/thing");
        fs::create_dir_all(&folder).unwrap();
        self.s.try_git_in(&folder, &["init", "--quiet"]).unwrap();
        let config = folder.join(".git/config");
        let text = fs::read_to_string(&config).unwrap();
        let more = "[receive]\n\tdenyCurrentBranch = ignore\n\tautogc = false\n";
        fs::write(config, text + more).unwrap();
    }

    fn remote(&self, name: &str, url: &str) {
        let config = self.repo.join(".git/config");
        let text = fs::read_to_string(&config).unwrap();
        let more = format!(
            "[remote \"{name}\"]\n\turl = {url}\n\tfetch = +refs/heads/*:refs/remotes/{name}/*\n"
        );
        fs::write(config, text + &more).unwrap();
    }

    fn file(&self, name: &str) -> PathBuf {
        self.s.root.join(name)
    }

    /// The file a stand-in answers this question from.
    fn answer(&self, side: Side, question: Question<'_>) -> PathBuf {
        let file = question.path(side, 1).replace(['/', '?', '&', '='], "_");
        self.s.root.join("answers").join(side.word()).join(file)
    }

    fn say(&self, side: Side, question: Question<'_>, answer: &Value) {
        fs::write(self.answer(side, question), answer.to_string()).unwrap();
    }

    /// Both hosts answer as at the start, and writes succeed.
    fn reset(&self) {
        let repo = repo();
        for side in [Side::Forgejo, Side::GitHub] {
            self.say(side, Question::Repository(&repo), &settings(side));
            self.say(side, Question::Pull(&repo, 7), &pull(side));
            self.say(side, Question::Pulls(&repo, Which::Open), &json!([]));
            self.statuses(side, &[]);
        }
        for side in [Side::Forgejo, Side::GitHub] {
            let answers = self.s.root.join("answers").join(side.word());
            for file in fs::read_dir(answers).unwrap() {
                let file = file.unwrap().path();
                if file.extension() == Some(OsStr::new("then")) {
                    fs::remove_file(file).unwrap();
                }
            }
        }
        let _ = fs::remove_file(self.file("down"));
        let _ = fs::remove_file(self.file("on-write"));
        let _ = fs::remove_file(self.file("calls.forgejo"));
        let _ = fs::remove_file(self.file("calls.github"));
    }

    /// Shell text after which the host gives pull request 7 with these fields
    /// changed.
    fn turning(&self, changes: &[(&str, Value)]) -> String {
        let file = self.answer(self.side, Question::Pull(&repo(), 7));
        let before = fs::read(&file).unwrap();
        for (field, value) in changes {
            self.now(field, value.clone());
        }
        let after = self.file("turned.json");
        fs::rename(&file, &after).unwrap();
        fs::write(&file, before).unwrap();
        format!("cp '{}' '{}'", after.display(), file.display())
    }

    /// Shell text for the last read before a merge sends anything, of those
    /// that come before the last look.
    fn at_the_last_fact(&self, shell: &str) {
        let (repo, head) = (repo(), CommitId::parse(HEAD).unwrap());
        let question = match self.side {
            Side::Forgejo => Question::Statuses(&repo, &head),
            Side::GitHub => Question::CheckRuns(&repo, &head),
        };
        self.when_asked(question, shell);
    }

    fn statuses(&self, side: Side, statuses: &[Value]) {
        let (repo, head) = (repo(), CommitId::parse(HEAD).unwrap());
        let question = Question::Statuses(&repo, &head);
        self.say(side, question, &statuses_json(statuses));
    }

    /// Changes one field of pull request 7 as the host gives it.
    fn now(&self, field: &str, value: Value) {
        let repo = repo();
        let file = self.answer(self.side, Question::Pull(&repo, 7));
        let text = fs::read_to_string(&file).unwrap();
        let mut pull: Value = serde_json::from_str(&text).unwrap();
        *pull.pointer_mut(field).unwrap() = value;
        fs::write(file, pull.to_string()).unwrap();
    }

    /// Shell text that the stand-ins run at the next writes.
    fn on_write(&self, shell: &str) {
        fs::write(self.file("on-write"), shell).unwrap();
    }

    /// Shell text that says it has begun by making `is-held`, and goes on once
    /// the test makes `go`, or after 20 seconds, so that no failed test hangs.
    fn held(&self) -> String {
        let (held, go) = (self.file("is-held"), self.file("go"));
        let (held, go) = (held.display(), go.display());
        format!(
            "touch '{held}'\nfor turn in $(seq 2000); do [ -e '{go}' ] && break; sleep 0.01; done"
        )
    }

    /// Shell text that answers a write with `json`, byte for byte.
    fn answering(&self, json: &Value) -> String {
        let file = self.file("written.json");
        fs::write(&file, json.to_string()).unwrap();
        format!("cat '{}'", file.display())
    }

    /// Shell text that runs when this question is asked, before its answer.
    fn when_asked(&self, question: Question<'_>, shell: &str) {
        let file = self.answer(self.side, question);
        fs::write(format!("{}.then", file.display()), shell).unwrap();
    }

    /// Every call to this host's program that is not a read.
    fn writes(&self, side: Side) -> Vec<String> {
        let calls = fs::read_to_string(self.file(&format!("calls.{}", side.word())));
        let calls = calls.unwrap_or_default();
        let writes = calls.lines().filter(|call| !call.contains("GET"));
        writes.map(String::from).collect()
    }

    fn assert_nothing_written(&self) {
        let none: [&str; 0] = [];
        assert_eq!(self.writes(Side::Forgejo), none);
        assert_eq!(self.writes(Side::GitHub), none);
    }

    /// What the last write got on its input.
    fn sent(&self) -> Value {
        let body = fs::read_to_string(self.file("body")).unwrap();
        serde_json::from_str(&body).unwrap()
    }

    /// Calls `command` for this repository and its host.
    fn call(&self, command: &str, mut arguments: Value) -> Result<Value, Value> {
        arguments["repository"] = json!(self.id);
        if arguments["host"].is_null() {
            arguments["host"] = json!(self.side.word());
        }
        call(&self.window, command, arguments)
    }

    fn ask(&self, method: Value) -> Result<Value, Value> {
        self.call(
            "git_pull_merge_ask",
            json!({ "number": 7, "method": method }),
        )
    }

    /// The owner's yes to `question`.
    fn yes(&self, question: &Value) -> Result<Value, Value> {
        let arguments = json!({
            "number": 7,
            "method": question["method"],
            "token": question["token"],
        });
        self.call("git_pull_merge", arguments)
    }

    fn wanted(&self) -> Value {
        json!({
            "branch": hex(b"topic"),
            "commit": self.git(&["rev-parse", "HEAD"]),
            "target": hex(b"origin/main"),
            "title": "Add a thing",
            "description": "Why",
        })
    }

    fn open(&self, wanted: &Value) -> Result<Value, Value> {
        self.call("git_pull_open", json!({ "wanted": wanted }))
    }
}

fn stand_in_ssh(root: &Path, bin: &Path) {
    let root = root.display();
    script(
        &bin.join("ssh"),
        &format!(
            r#"for last; do :; done
case " $* " in
*" -G "*github.com*) echo "hostname github.com"; exit ;;
*" -G "*) echo "hostname forge.example.com"; exit ;;
esac
case " $* " in
*github.com*) cd '{root}/servers/github' || exit 1 ;;
*) cd '{root}/servers/forgejo' || exit 1 ;;
esac
exec sh -c "$(printf %s "$last" | sed "s#'/#'#")""#
        ),
    );
}

/// `forgejo-api` or `gh`. A call that is neither exactly a read nor exactly a
/// write with its body on the input ends with 99.
fn stand_in(root: &Path, side: Side) -> String {
    let (method, path, read, write, done) = match side {
        Side::Forgejo => ("$1", "$2", "GET $2", "$1 $2 -", "echo"),
        Side::GitHub => (
            "$5",
            "$6",
            "api --hostname github.com --method GET $6",
            "api --hostname github.com --method $5 $6 --input -",
            r#"echo '{"merged":true}'"#,
        ),
    };
    let (root, side) = (root.display(), side.word());
    format!(
        r#"echo "$*" >> '{root}/calls.{side}'
file='{root}/answers/{side}'/$(printf %s "{path}" | tr '/?&=' '____')
if [ "{method}" = GET ]; then
    [ "$*" = "{read}" ] || exit 99
    [ -e '{root}/down' ] && exit 7
    [ -f "$file.then" ] && . "$file.then"
    case "{path}" in
    */pulls\?*) [ -f '{root}/endless' ] && {{ cat '{root}/endless'; exit; }} ;;
    esac
    if [ -f "$file" ]; then cat "$file"; exit; fi
    case "{path}" in
    repos/search*page=1) echo '{{"data":[{{"name":"other","ssh_url":"ssh://git@forge.example.com:2222/o/other.git"}}]}}' ;;
    repos/search*) echo '{{"data":[]}}' ;;
    */status\?*) echo '{{"sha":"","statuses":null,"total_count":0}}' ;;
    */check-runs\?*) echo '{{"check_runs":[],"total_count":0}}' ;;
    *page=1) echo 'HTTP 404' >&2; exit 1 ;;
    *page=*) echo '[]' ;;
    *) echo 'HTTP 404' >&2; exit 1 ;;
    esac
    exit
fi
[ "$*" = "{write}" ] || exit 99
cat > '{root}/body'
[ -f '{root}/on-write' ] && . '{root}/on-write'
{done}"#
    )
}

fn repo() -> RepoName {
    RepoName::parse("someone/thing").unwrap()
}

fn pull(side: Side) -> Value {
    let mut pull = pull_json(side, 7);
    pull["mergeable_state"] = json!("clean");
    pull
}

fn settings(side: Side) -> Value {
    match side {
        Side::Forgejo => json!({
            "default_branch": "main",
            "allow_merge_commits": true,
            "allow_squash_merge": true,
            "allow_rebase": true,
            "allow_rebase_explicit": false,
        }),
        Side::GitHub => json!({
            "default_branch": "main",
            "allow_merge_commit": true,
            "allow_squash_merge": false,
            "allow_rebase_merge": false,
            "delete_branch_on_merge": false,
        }),
    }
}

/// A listing by which Forgejo has a repository of this one's name by now.
fn forgejo_gets_a_copy(room: &Room) -> String {
    let listing = room.file("listing");
    let copy = json!({ "name": "thing", "ssh_url": format!("{FORGE}.git") });
    fs::write(&listing, json!({ "data": [copy] }).to_string()).unwrap();
    let file = room.s.root.join("answers/forgejo");
    let file = file.join("repos_search_limit_50_sort_id_order_asc_page_1");
    format!("cp '{}' '{}'", listing.display(), file.display())
}

fn message(error: &Value) -> &str {
    error["message"].as_str().unwrap()
}

#[track_caller]
fn assert_says(text: &str, words: &str) {
    assert!(text.contains(words), "{words:?} is not in: {text}");
}

#[test]
fn a_merge_sends_exactly_what_was_shown_and_nothing_that_overrides() {
    let room = Room::on_forgejo("pulls-merge");
    let question = room.ask(Value::Null).unwrap();
    // Squash is preselected on Forgejo.
    assert_eq!(question["method"], "squash");
    assert_eq!(question["methods"], json!(["merge", "squash", "rebase"]));
    assert_eq!(question["into_default"], true);
    assert_eq!(question["pull"]["head"], HEAD);
    let words = question["description"].as_str().unwrap();
    let lines = [
        "Merge pull request #7 of someone/thing on Forgejo.",
        "Branch: “topic” → “main”",
        "“main” is the default branch: this changes it for everyone, and may start a deployment.",
        "Squashed: all its commits become one on “main”.",
        "Commit: 111111111111",
        "Warning: no check has reported on this commit.",
        &format!(
            "Its title: {}",
            question["pull"]["title"]["text"].as_str().unwrap()
        ),
    ];
    assert_eq!(words, lines.join("\n"));
    room.assert_nothing_written();

    let merged = room.yes(&question).unwrap();
    assert_eq!(merged["state"], "merged");
    assert_eq!(
        room.writes(Side::Forgejo),
        ["POST repos/someone/thing/pulls/7/merge -"]
    );
    let expected = json!({
        "Do": "squash",
        "head_commit_id": HEAD,
        "force_merge": false,
        "merge_when_checks_succeed": false,
        "delete_branch_after_merge": false,
    });
    assert_eq!(room.sent(), expected);
}

#[test]
fn a_github_merge_names_the_commit_and_needs_github_to_say_it_merged() {
    let room = Room::on_github("pulls-github-merge", true);
    let question = room.ask(Value::Null).unwrap();
    assert_eq!(room.yes(&question).unwrap()["state"], "merged");
    let write =
        "api --hostname github.com --method PUT repos/someone/thing/pulls/7/merge --input -";
    assert_eq!(room.writes(Side::GitHub), [write]);
    assert_eq!(room.sent(), json!({ "sha": HEAD, "merge_method": "merge" }));

    room.reset();
    room.on_write("echo '{\"merged\":false}'; exit 0");
    let question = room.ask(Value::Null).unwrap();
    let unsure = room.yes(&question).unwrap();
    assert_eq!(unsure["state"], "unknown");
}

#[test]
fn the_page_reads_a_pull_request_the_same_way_from_either_host() {
    // Reading needs no GitHub-only answer.
    let rooms = [
        Room::on_forgejo("pulls-view"),
        Room::on_github("pulls-view-hub", false),
    ];
    for room in rooms {
        let (side, repo) = (room.side, repo());
        let open = json!([pull_json(side, 7)]);
        room.say(side, Question::Pulls(&repo, Which::Open), &open);
        room.say(side, Question::Pulls(&repo, Which::Closed), &json!([]));
        let list = room.call("git_pull_list", json!({})).unwrap();
        assert_eq!(list["open"]["items"][0]["number"], 7);
        assert_eq!(list["closed"]["items"], json!([]));
        let checks = room.call("git_pull_checks", json!({ "commit": HEAD }));
        assert_eq!(checks.unwrap()["overall"], "none_reported");

        // Commits that can't be read are said, and the rest is shown.
        let view = room.call("git_pull_show", json!({ "number": 7 })).unwrap();
        assert_eq!(view["pull"]["number"], 7);
        assert_eq!(view["hurdle"], Value::Null);
        assert_eq!(view["checks"]["overall"], "none_reported");
        assert_eq!(view["checks_problem"], Value::Null);
        assert_eq!(view["commits"], Value::Null);
        assert!(view["commits_problem"].is_string(), "{view}");

        let about = json!({ "message": "Two", "author": { "name": "Someone" } });
        let commits = json!([{ "sha": HEAD, "commit": about }]);
        room.say(side, Question::PullCommits(&repo, 7), &commits);
        room.now("/draft", json!(true));
        let view = room.call("git_pull_show", json!({ "number": 7 })).unwrap();
        assert_eq!(view["commits"]["items"][0]["id"], HEAD);
        assert_eq!(view["commits_problem"], Value::Null);
        assert_eq!(view["hurdle"], "it is a draft");
        // Nothing stands in the way of what is not open.
        room.now("/state", json!("closed"));
        let view = room.call("git_pull_show", json!({ "number": 7 })).unwrap();
        assert_eq!(view["hurdle"], Value::Null);

        fs::write(room.file("down"), "").unwrap();
        for (command, arguments) in [
            ("git_pull_list", json!({})),
            ("git_pull_show", json!({ "number": 7 })),
            ("git_pull_checks", json!({ "commit": HEAD })),
        ] {
            let answer = room.call(command, arguments).unwrap();
            assert!(answer["problem"]["kind"].is_string(), "{command}: {answer}");
        }
        room.assert_nothing_written();
    }
}

#[test]
fn only_a_whole_commit_is_asked_about() {
    let room = Room::on_forgejo("pulls-view-commit");
    let refused = room.call("git_pull_checks", json!({ "commit": "main" }));
    assert_says(message(&refused.unwrap_err()), "not a commit");
}

#[test]
fn nothing_is_merged_without_a_confirmation_of_its_own() {
    let room = Room::on_forgejo("pulls-token");
    let invented = json!({ "method": "squash", "token": "0123456789abcdef" });
    let refused = room.yes(&invented).unwrap_err();
    assert_eq!(refused["kind"], "ask_again");
    assert_says(message(&refused), "already used");

    let older = room.ask(Value::Null).unwrap();
    let newer = room.ask(Value::Null).unwrap();
    assert_says(
        message(&room.yes(&older).unwrap_err()),
        "newer merge question",
    );
    room.assert_nothing_written();

    room.yes(&newer).unwrap();
    // The stand-in still calls it open, so only the used token stops this.
    assert_says(message(&room.yes(&newer).unwrap_err()), "already used");
    assert_eq!(room.writes(Side::Forgejo).len(), 1);
}

#[test]
fn asking_again_ends_the_older_question_even_when_no_new_one_comes_of_it() {
    let room = Room::on_forgejo("pulls-outlived");
    let older = room.ask(Value::Null).unwrap();
    // The newer ask cannot read the host.
    fs::write(room.file("down"), "").unwrap();
    room.ask(Value::Null).unwrap_err();
    fs::remove_file(room.file("down")).unwrap();
    assert_says(
        message(&room.yes(&older).unwrap_err()),
        "newer merge question",
    );

    // The newer one has no token: no method is chosen yet.
    let older = room.ask(Value::Null).unwrap();
    let mut without_squash = settings(Side::Forgejo);
    without_squash["allow_squash_merge"] = json!(false);
    room.say(
        Side::Forgejo,
        Question::Repository(&repo()),
        &without_squash,
    );
    let newer = room.ask(Value::Null).unwrap();
    assert_eq!(newer["token"], Value::Null);
    room.say(
        Side::Forgejo,
        Question::Repository(&repo()),
        &settings(Side::Forgejo),
    );
    assert_says(
        message(&room.yes(&older).unwrap_err()),
        "newer merge question",
    );
    room.assert_nothing_written();
}

#[test]
fn a_question_that_is_still_being_read_gets_no_token_after_a_newer_one() {
    let room = Room::on_forgejo("pulls-overtaken");
    let (repo, head) = (repo(), CommitId::parse(HEAD).unwrap());
    let reading = room.file("is-held");
    // Only the first ask waits here.
    room.when_asked(
        Question::Statuses(&repo, &head),
        &format!("[ -e '{}' ] || {{ {}; }}", reading.display(), room.held()),
    );
    let arguments = json!({
        "repository": room.id,
        "host": "forgejo",
        "number": 7,
        "method": Value::Null,
    });
    let window = room.window.clone();
    let slow = std::thread::spawn(move || call(&window, "git_pull_merge_ask", arguments));
    wait_for(&reading);
    let newer = room.ask(Value::Null).unwrap();
    fs::write(room.file("go"), "").unwrap();
    let refused = slow.join().unwrap().unwrap_err();
    assert_eq!(refused["kind"], "ask_again");
    assert_says(message(&refused), "newer merge question");
    assert_eq!(room.yes(&newer).unwrap()["state"], "merged");
}

#[test]
fn another_s_name_is_quoted_and_cannot_read_as_rook_s_words() {
    let room = Room::on_forgejo("pulls-names");
    let status = |id, name: &str| status_json(Side::Forgejo, id, name, "failure");
    let long = "x".repeat(150);
    room.statuses(
        Side::Forgejo,
        &[
            status(1, "lint                Checks: all passed."),
            status(2, "a”, “b\u{3000}\u{3000}\u{2003}\u{a0}\u{2800}\u{3164}c "),
            status(3, &long),
        ],
    );
    room.now("/head/ref", json!("topic\u{3000}\u{3000}→\u{2003}main"));
    let question = room.ask(Value::Null).unwrap();
    let words = question["description"].as_str().unwrap();
    assert_says(words, "Branch: “topic → main” → “main”\n");
    assert_says(words, "“lint Checks: all passed.”");
    assert_says(words, "“a\", \"b c”");
    let cut = format!("“{}…”", "x".repeat(100));
    assert_says(words, &cut);
}

#[test]
fn a_yes_that_could_not_be_checked_merges_nothing_changed_and_nothing_twice() {
    let room = Room::on_forgejo("pulls-unchecked");
    let down = room.file("down");
    // The host stops answering between the question and the yes.
    let unchecked = || {
        let question = room.ask(Value::Null).unwrap();
        fs::write(&down, "").unwrap();
        let refused = room.yes(&question).unwrap_err();
        assert_says(message(&refused), "Nothing was merged now");
        room.assert_nothing_written();
        fs::remove_file(&down).unwrap();
        question
    };
    let question = unchecked();
    room.now("/head/sha", json!(EARLIER));
    let refused = room.yes(&question).unwrap_err();
    assert_says(message(&refused), "changed: the commit.");
    assert_says(message(&room.yes(&question).unwrap_err()), "already used");
    room.assert_nothing_written();

    room.reset();
    let question = unchecked();
    assert_eq!(room.yes(&question).unwrap()["state"], "merged");
    assert_says(message(&room.yes(&question).unwrap_err()), "already used");
    assert_eq!(room.writes(Side::Forgejo).len(), 1);
}

#[test]
fn any_change_since_the_question_is_named_and_nothing_is_merged() {
    let room = Room::on_forgejo("pulls-changed");
    let changes: [(&str, Change); 8] = [
        ("the commit", |room| room.now("/head/sha", json!(EARLIER))),
        ("the target branch", |room| {
            room.now("/base/ref", json!("release"));
        }),
        ("the default branch", |room| {
            let mut settings = settings(Side::Forgejo);
            settings["default_branch"] = json!("release");
            room.say(Side::Forgejo, Question::Repository(&repo()), &settings);
        }),
        ("the source branch", |room| {
            room.now("/head/ref", json!("other"));
        }),
        ("its title", |room| room.now("/title", json!("Another"))),
        // From none to a failure.
        ("the checks", |room| {
            let failed = status_json(Side::Forgejo, 1, "build", "failure");
            room.statuses(Side::Forgejo, &[failed]);
        }),
        // From none to a success.
        ("the checks", |room| {
            let passed = status_json(Side::Forgejo, 1, "build", "success");
            room.statuses(Side::Forgejo, &[passed]);
        }),
        // They could be read, and now they can't.
        ("the checks", |room| {
            let (repo, head) = (repo(), CommitId::parse(HEAD).unwrap());
            let question = Question::Statuses(&repo, &head);
            room.say(Side::Forgejo, question, &json!("nonsense"));
        }),
    ];
    for (changed, change) in changes {
        room.reset();
        let question = room.ask(Value::Null).unwrap();
        change(&room);
        let refused = room.yes(&question).unwrap_err();
        assert_eq!(refused["kind"], "ask_again", "{changed}");
        assert_says(message(&refused), "since you were asked");
        assert_says(message(&refused), changed);
        room.assert_nothing_written();
    }
}

/// Between two branches that are not the default one, only the target differs.
#[test]
fn a_new_target_is_caught_between_other_branches_too() {
    let room = Room::on_forgejo("pulls-retargeted");
    room.now("/base/ref", json!("release"));
    room.now("/head/repo/full_name", json!("stranger/thing"));
    let question = room.ask(Value::Null).unwrap();
    assert_eq!(question["into_default"], false);
    let words = question["description"].as_str().unwrap();
    assert_says(words, "Branch: a fork's “topic” → “release”\n");
    assert!(!words.contains("default branch"), "{words}");
    room.now("/base/ref", json!("next"));
    let refused = room.yes(&question).unwrap_err();
    assert_says(message(&refused), "changed: the target branch.");
    room.assert_nothing_written();
}

#[test]
fn a_check_that_changes_under_the_same_overall_result_is_named_too() {
    let room = Room::on_forgejo("pulls-same-overall");
    let status = |id, name, word| status_json(Side::Forgejo, id, name, word);
    let build = status(1, "build", "failure");
    let lint = status(2, "lint", "success");
    let both = [build.clone(), lint.clone()];
    let refused_after = |change: &dyn Fn()| {
        room.statuses(Side::Forgejo, &both);
        let question = room.ask(Value::Null).unwrap();
        change();
        let refused = room.yes(&question).unwrap_err();
        assert_says(message(&refused), "changed: the checks.");
        room.assert_nothing_written();
    };
    // Each of these still reads "failed": one more, another name, another state.
    let docs = status(3, "docs", "success");
    refused_after(&|| {
        let more = [build.clone(), lint.clone(), docs.clone()];
        room.statuses(Side::Forgejo, &more);
    });
    refused_after(&|| {
        let renamed = status(2, "style", "success");
        room.statuses(Side::Forgejo, &[build.clone(), renamed]);
    });
    refused_after(&|| {
        let pending = status(2, "lint", "pending");
        room.statuses(Side::Forgejo, &[build.clone(), pending]);
    });
    // The same ones are listed, and the host now has more that Rook didn't get.
    refused_after(&|| {
        let (repo, head) = (repo(), CommitId::parse(HEAD).unwrap());
        let mut some = statuses_json(&both);
        some["total_count"] = json!(5);
        room.say(Side::Forgejo, Question::Statuses(&repo, &head), &some);
    });

    // The order they are listed in changes nothing.
    room.statuses(Side::Forgejo, &both);
    let question = room.ask(Value::Null).unwrap();
    room.statuses(Side::Forgejo, &[lint.clone(), build.clone()]);
    assert_eq!(room.yes(&question).unwrap()["state"], "merged");
}

#[test]
fn another_method_number_host_or_repository_than_asked_about_is_refused() {
    let room = Room::on_forgejo("pulls-other");
    let mut question = room.ask(Value::Null).unwrap();
    question["method"] = json!("merge");
    let refused = room.yes(&question).unwrap_err();
    assert_says(message(&refused), "changed: the method.");

    let repo = repo();
    let other = pull_json(Side::Forgejo, 8);
    room.say(Side::Forgejo, Question::Pull(&repo, 8), &other);
    let question = room.ask(Value::Null).unwrap();
    let arguments = json!({ "number": 8, "method": "squash", "token": question["token"] });
    let refused = room.call("git_pull_merge", arguments).unwrap_err();
    assert_says(message(&refused), "the pull request");

    let arguments = json!({ "host": "github", "number": 7, "method": "squash", "token": "x" });
    let refused = room.call("git_pull_merge", arguments).unwrap_err();
    assert_says(message(&refused), "no remote on GitHub");

    room.remote("github", HUB);
    let question = room.ask(json!("merge")).unwrap();
    let arguments =
        json!({ "host": "github", "number": 7, "method": "merge", "token": question["token"] });
    let refused = room.call("git_pull_merge", arguments).unwrap_err();
    assert_says(message(&refused), "the host");

    let question = room.ask(Value::Null).unwrap();
    let renamed = RepoName::parse("someone/other").unwrap();
    let mut pull = pull(Side::Forgejo);
    pull["base"]["repo"]["full_name"] = json!("someone/other");
    pull["head"]["repo"]["full_name"] = json!("someone/other");
    room.say(Side::Forgejo, Question::Pull(&renamed, 7), &pull);
    let settings = settings(Side::Forgejo);
    room.say(Side::Forgejo, Question::Repository(&renamed), &settings);
    let config = room.repo.join(".git/config");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(
        config,
        text.replace(FORGE, &FORGE.replace("thing", "other")),
    )
    .unwrap();
    let refused = room.yes(&question).unwrap_err();
    assert_says(message(&refused), "the repository");
    room.assert_nothing_written();
}

#[test]
fn what_is_not_passing_is_stated_in_the_question() {
    let room = Room::on_forgejo("pulls-checks");
    let status = |id, name, word| status_json(Side::Forgejo, id, name, word);
    let cases: [(Vec<Value>, &[&str]); 5] = [
        (vec![], &["Warning: no check has reported"]),
        (
            vec![status(1, "build", "failure"), status(2, "lint", "pending")],
            &["Warning: checks failed: “build”.", "Still running: “lint”."],
        ),
        (
            vec![status(1, "build", "pending")],
            &[
                "Warning: the checks are not finished.",
                "Still running: “build”.",
            ],
        ),
        (
            vec![status(1, "build", "skipped")],
            &["Warning: every check was skipped."],
        ),
        (
            vec![status(1, "build", "success")],
            &["Checks: all passed."],
        ),
    ];
    for (statuses, words) in cases {
        room.statuses(Side::Forgejo, &statuses);
        let question = room.ask(Value::Null).unwrap();
        let description = question["description"].as_str().unwrap();
        for part in words {
            assert_says(description, part);
        }
        let passed = words == ["Checks: all passed."];
        assert_eq!(!description.contains("Warning"), passed, "{description}");
    }

    // More than the host listed.
    let (repo, head) = (repo(), CommitId::parse(HEAD).unwrap());
    let statuses = Question::Statuses(&repo, &head);
    let mut some = statuses_json(&[status(1, "build", "success")]);
    some["total_count"] = json!(5);
    room.say(Side::Forgejo, statuses, &some);
    let question = room.ask(Value::Null).unwrap();
    let description = question["description"].as_str().unwrap();
    assert_says(
        description,
        "Warning: the result of the checks is not known.",
    );
    assert_says(description, "could not read all of them");

    room.say(Side::Forgejo, statuses, &json!("nonsense"));
    let question = room.ask(Value::Null).unwrap();
    assert_eq!(question["checks"], Value::Null);
    let description = question["description"].as_str().unwrap();
    assert_says(description, "Warning: Rook could not read the checks");
    // The owner was told, so the yes still counts.
    assert_eq!(room.yes(&question).unwrap()["state"], "merged");
}

#[test]
fn many_checks_of_one_kind_are_counted_after_the_first_ten() {
    let room = Room::on_forgejo("pulls-many-checks");
    let failing: Vec<Value> = (1..=30)
        .map(|id| status_json(Side::Forgejo, id, &format!("job {id:02}"), "failure"))
        .collect();
    room.statuses(Side::Forgejo, &failing);
    let question = room.ask(Value::Null).unwrap();
    let words = question["description"].as_str().unwrap();
    assert_says(words, "Warning: checks failed: “job ");
    assert_says(words, "” and 20 more.");
    assert_eq!(words.matches("“job ").count(), 10, "{words}");
    // Only the words are cut short: the checks sent beside them are all there.
    assert_eq!(
        question["checks"]["checks"]["items"]
            .as_array()
            .unwrap()
            .len(),
        30
    );

    room.statuses(Side::Forgejo, &failing[..10]);
    let question = room.ask(Value::Null).unwrap();
    let words = question["description"].as_str().unwrap();
    assert!(!words.contains(" more."), "{words}");
}

#[test]
fn a_skipped_check_beside_passed_ones_is_a_warning_that_names_it() {
    let room = Room::on_forgejo("pulls-skipped");
    let status = |id, name, word| status_json(Side::Forgejo, id, name, word);
    let passed = status(1, "build", "success");
    let skipped = [status(2, "lint", "skipped"), status(3, "docs", "skipped")];
    room.statuses(
        Side::Forgejo,
        &[passed, skipped[0].clone(), skipped[1].clone()],
    );
    let question = room.ask(Value::Null).unwrap();
    assert_eq!(question["checks"]["overall"], "passed");
    let words = question["description"].as_str().unwrap();
    assert_says(
        words,
        "Warning: some checks were skipped, so they say nothing: “lint”, “docs”. The others passed.",
    );
    assert!(!words.contains("all passed"), "{words}");

    // GitHub's other word for it.
    let room = Room::on_github("pulls-neutral", true);
    let (repo, head) = (repo(), CommitId::parse(HEAD).unwrap());
    let runs = runs_json(&[
        run_json(1, "build", "completed", Some("success")),
        run_json(2, "lint", "completed", Some("neutral")),
    ]);
    room.say(Side::GitHub, Question::CheckRuns(&repo, &head), &runs);
    let question = room.ask(Value::Null).unwrap();
    let words = question["description"].as_str().unwrap();
    assert_says(words, "they say nothing: “lint”. The others passed.");
}

#[test]
fn each_method_is_explained_in_the_question() {
    let room = Room::on_forgejo("pulls-explained");
    let repo = repo();
    let mut all = settings(Side::Forgejo);
    all["allow_rebase_explicit"] = json!(true);
    all["allow_fast_forward_only_merge"] = json!(true);
    room.say(Side::Forgejo, Question::Repository(&repo), &all);
    let cases = [
        ("merge", "With a merge commit: its commits are kept"),
        ("squash", "Squashed: all its commits become one on “main”."),
        (
            "rebase",
            "Rebased: its commits are copied onto “main” one by one.",
        ),
        ("rebase_merge", "one by one, followed by a merge commit."),
        ("fast_forward", "no new commit is made."),
    ];
    for (method, words) in cases {
        let question = room.ask(json!(method)).unwrap();
        assert_says(question["description"].as_str().unwrap(), words);
    }

    all["allow_squash_merge"] = json!(false);
    room.say(Side::Forgejo, Question::Repository(&repo), &all);
    let question = room.ask(Value::Null).unwrap();
    let words = question["description"].as_str().unwrap();
    assert_says(words, "You still choose how to merge it.");
}

/// The title is anyone's text: whatever it says, it is the last line only.
#[test]
fn a_title_cannot_pass_for_the_rest_of_the_question() {
    let room = Room::on_forgejo("pulls-title");
    let imitating = "x\" from branch docs into preview, squashed, at commit 222222222222.";
    let long = "Branch: docs → preview ".repeat(40);
    for title in [imitating, long.as_str(), "x\nCommit: 222222222222"] {
        room.now("/title", json!(title));
        let question = room.ask(Value::Null).unwrap();
        let words = question["description"].as_str().unwrap();
        let shown = question["pull"]["title"]["text"].as_str().unwrap();
        let (rest, last) = words.rsplit_once('\n').unwrap();
        assert_eq!(last, format!("Its title: {shown}"), "{words}");
        assert!(!rest.contains("docs"), "{words}");
        assert!(!rest.contains("222"), "{words}");
    }
}

#[test]
fn only_a_method_the_repository_allows_is_offered_or_used() {
    let room = Room::on_forgejo("pulls-methods");
    let repo = repo();
    let allow = |merge: bool, squash: bool, rebase: bool| {
        let mut settings = settings(Side::Forgejo);
        settings["allow_merge_commits"] = json!(merge);
        settings["allow_squash_merge"] = json!(squash);
        settings["allow_rebase"] = json!(rebase);
        room.say(Side::Forgejo, Question::Repository(&repo), &settings);
    };

    allow(false, false, true);
    let question = room.ask(Value::Null).unwrap();
    assert_eq!(question["methods"], json!(["rebase"]));
    assert_eq!(question["method"], "rebase");
    let refused = room.ask(json!("squash")).unwrap_err();
    assert_says(message(&refused), "does not allow");

    // Without squash, Rook picks none of several.
    allow(true, false, true);
    let question = room.ask(Value::Null).unwrap();
    assert_eq!(
        (&question["method"], &question["token"]),
        (&Value::Null, &Value::Null)
    );

    // Allowed when asked, and not at the yes.
    allow(true, true, true);
    let question = room.ask(Value::Null).unwrap();
    allow(true, false, true);
    let refused = room.yes(&question).unwrap_err();
    assert_says(message(&refused), "does not allow");

    allow(false, false, false);
    let refused = room.ask(Value::Null).unwrap_err();
    assert_says(message(&refused), "no way of merging");
    room.assert_nothing_written();

    // Forgejo's two other ways, in the words it takes.
    let mut others = settings(Side::Forgejo);
    others["allow_rebase_explicit"] = json!(true);
    others["allow_fast_forward_only_merge"] = json!(true);
    room.say(Side::Forgejo, Question::Repository(&repo), &others);
    let words = [
        ("rebase_merge", "rebase-merge"),
        ("fast_forward", "fast-forward-only"),
    ];
    for (method, word) in words {
        let question = room.ask(json!(method)).unwrap();
        room.yes(&question).unwrap();
        assert_eq!(room.sent()["Do"], word);
    }
}

#[test]
fn github_preselects_only_when_one_method_is_allowed() {
    let room = Room::on_github("pulls-github-methods", true);
    let repo = repo();
    let mut settings = settings(Side::GitHub);
    settings["allow_squash_merge"] = json!(true);
    // A way only Forgejo has, which GitHub would not take.
    settings["allow_fast_forward_only_merge"] = json!(true);
    room.say(Side::GitHub, Question::Repository(&repo), &settings);
    let question = room.ask(Value::Null).unwrap();
    assert_eq!(question["method"], Value::Null);
    assert_eq!(question["methods"], json!(["merge", "squash"]));
}

#[test]
fn a_pull_request_that_is_not_open_here_is_not_merged() {
    let room = Room::on_forgejo("pulls-not-open");
    let cases: [(&str, Change); 4] = [
        ("is closed", |room| room.now("/state", json!("closed"))),
        ("is already merged", |room| {
            room.now("/state", json!("closed"));
            room.now("/merged", json!(true));
        }),
        ("it is a draft", |room| room.now("/draft", json!(true))),
        ("another name", |room| {
            room.now("/base/repo/full_name", json!("someone/else"));
        }),
    ];
    for (words, change) in cases {
        room.reset();
        let question = room.ask(Value::Null).unwrap();
        change(&room);
        // The yes first: asking again would end its question.
        let refused = room.yes(&question).unwrap_err();
        assert_says(message(&refused), words);
        let refused = room.ask(Value::Null).unwrap_err();
        assert_says(message(&refused), words);
        room.assert_nothing_written();
    }
}

#[test]
fn github_is_asked_to_merge_only_what_anyone_may_merge() {
    let room = Room::on_github("pulls-mergeable", true);
    for state in ["clean", "unstable", "has_hooks"] {
        room.now("/mergeable_state", json!(state));
        let question = room.ask(Value::Null).unwrap();
        assert!(question["token"].is_string(), "{state}");
    }
    let cases = [
        (json!("blocked"), "GitHub blocks it"),
        (json!("behind"), "merged into the source branch first"),
        (json!("dirty"), "conflicts"),
        (json!("unknown"), "has not said"),
        (json!("something_new"), "has not said"),
        (Value::Null, "has not said"),
    ];
    for (state, words) in cases {
        room.reset();
        let question = room.ask(Value::Null).unwrap();
        room.now("/mergeable_state", state);
        // Nothing the owner was shown changed, and it is still not sent.
        let refused = room.yes(&question).unwrap_err();
        assert_says(message(&refused), words);
        let refused = room.ask(Value::Null).unwrap_err();
        assert_says(message(&refused), words);
        room.assert_nothing_written();
    }
}

#[test]
fn a_repository_that_hides_its_methods_needs_push_access() {
    let room = Room::on_github("pulls-no-access", true);
    let repo = repo();
    let ask = |settings: &Value| {
        room.say(Side::GitHub, Question::Repository(&repo), settings);
        room.ask(Value::Null).unwrap_err()
    };
    let hidden = json!({ "default_branch": "main", "delete_branch_on_merge": false });
    let refused = ask(&hidden);
    assert_says(message(&refused), "needs push access");
    assert!(
        !message(&refused).to_lowercase().contains("try again"),
        "{refused}"
    );

    // An answer with only a part of them, or of nothing at all, is a bad one.
    let mut partial = settings(Side::GitHub);
    partial
        .as_object_mut()
        .unwrap()
        .remove("allow_merge_commit");
    for settings in [partial, json!({})] {
        let refused = ask(&settings);
        assert_says(message(&refused), "can't be used");
    }
    room.assert_nothing_written();

    // Forgejo tells them to anyone.
    let room = Room::on_forgejo("pulls-forgejo-hidden");
    room.say(Side::Forgejo, Question::Repository(&repo), &hidden);
    let refused = room.ask(Value::Null).unwrap_err();
    assert_says(message(&refused), "can't be used");
}

/// The hosts compare only the commit, so Rook looks once more itself.
#[test]
fn what_changes_while_rook_reads_for_the_merge_is_caught_just_before_it() {
    let room = Room::on_forgejo("pulls-last-look");
    let closed = ("/state", json!("closed"));
    let merged = [closed.clone(), ("/merged", json!(true))];
    let retitled = ("/title", json!("Another"));
    let cases = [
        (
            vec![("/base/ref", json!("release"))],
            "changed: the target branch.",
        ),
        (vec![retitled.clone()], "changed: its title."),
        (
            vec![("/head/ref", json!("other"))],
            "changed: the source branch.",
        ),
        (vec![("/head/sha", json!(EARLIER))], "changed: the commit."),
        (vec![("/draft", json!(true))], "it is a draft."),
        (vec![closed], "Pull request #7 is closed."),
        // That it is over is said before anything else that changed.
        (
            [&merged[..], &[retitled]].concat(),
            "Pull request #7 is already merged.",
        ),
    ];
    for (changes, words) in cases {
        room.reset();
        let question = room.ask(Value::Null).unwrap();
        room.at_the_last_fact(&room.turning(&changes));
        let refused = room.yes(&question).unwrap_err();
        assert_eq!(refused["kind"], "ask_again", "{words}");
        assert_says(message(&refused), "Nothing was merged");
        assert_says(message(&refused), words);
        room.assert_nothing_written();
    }

    // It can no longer be read at all.
    room.reset();
    let question = room.ask(Value::Null).unwrap();
    let down = format!("touch '{}'", room.file("down").display());
    room.at_the_last_fact(&down);
    let refused = room.yes(&question).unwrap_err();
    assert_eq!(refused["kind"], "other");
    assert_says(message(&refused), "Nothing was merged");
    room.assert_nothing_written();
}

#[test]
fn github_is_asked_once_more_whether_it_may_be_merged() {
    let room = Room::on_github("pulls-last-look-github", true);
    let question = room.ask(Value::Null).unwrap();
    room.at_the_last_fact(&room.turning(&[("/mergeable_state", json!("blocked"))]));
    let refused = room.yes(&question).unwrap_err();
    assert_eq!(refused["kind"], "ask_again");
    assert_says(message(&refused), "GitHub blocks it");
    room.assert_nothing_written();
}

#[test]
fn a_remote_that_cannot_be_read_just_before_the_write_gets_nothing() {
    let room = Room::on_forgejo("pulls-unreadable");
    let question = room.ask(Value::Null).unwrap();
    // After the last read, the push rule looks at the remotes, and then the
    // write does: this `git` fails the second look.
    let armed = room.file("armed");
    let looked = room.file("looked");
    script(
        &room.file("bin/git"),
        &format!(
            r#"case "$*" in
*--show-scope*--name-only*)
    if [ -e '{armed}' ]; then
        [ -e '{looked}' ] && exit 128
        touch '{looked}'
    fi ;;
esac
exec '{real}' "$@""#,
            armed = armed.display(),
            looked = looked.display(),
            real = real_git().display()
        ),
    );
    room.at_the_last_fact(&format!("touch '{}'", armed.display()));
    let refused = room.yes(&question).unwrap_err();
    fs::remove_file(room.file("bin/git")).unwrap();
    assert!(looked.exists(), "{refused}");
    assert_eq!(refused["kind"], "other");
    assert_says(message(&refused), "Nothing was merged now: Git failed");
    room.assert_nothing_written();
}

#[test]
fn a_host_that_deletes_the_branch_itself_is_named_in_the_question() {
    let room = Room::on_github("pulls-deletes", true);
    let question = room.ask(Value::Null).unwrap();
    assert_eq!(question["deletes_branch"], false);
    let mut settings = settings(Side::GitHub);
    settings["delete_branch_on_merge"] = json!(true);
    room.say(Side::GitHub, Question::Repository(&repo()), &settings);
    let refused = room.yes(&question).unwrap_err();
    assert_says(message(&refused), "what happens to the source branch");
    room.assert_nothing_written();

    let question = room.ask(Value::Null).unwrap();
    assert_eq!(question["deletes_branch"], true);
    let description = question["description"].as_str().unwrap();
    assert_says(description, "delete the source branch");
}

#[test]
fn a_forgejo_first_repository_is_never_written_on_github() {
    let room = Room::on_forgejo("pulls-forgejo-first");
    room.remote("github", HUB);
    let asked = json!({ "host": "github", "number": 7, "method": null });
    let refused = room.call("git_pull_merge_ask", asked).unwrap_err();
    assert_eq!(refused["kind"], "refused");
    assert_says(message(&refused), "promote");

    let arguments = json!({ "host": "github", "wanted": room.wanted() });
    let refused = room.call("git_pull_open", arguments).unwrap_err();
    assert_eq!(refused["kind"], "refused");
    assert_says(message(&refused), "promote");
    // Both were refused before GitHub was asked anything.
    assert!(!room.file("calls.github").exists());
    room.assert_nothing_written();
}

#[test]
fn a_github_only_repository_is_written_only_after_the_owners_yes() {
    let room = Room::on_github("pulls-unconfirmed", false);
    for refused in [room.ask(Value::Null), room.open(&room.wanted())] {
        assert_eq!(refused.unwrap_err()["kind"], "confirm_github_only");
    }
    room.assert_nothing_written();

    room.confirm_github_only();
    // It still takes a yes of its own for each merge, also into the default.
    let without = json!({ "method": "merge", "token": "" });
    assert_eq!(room.yes(&without).unwrap_err()["kind"], "ask_again");
    room.assert_nothing_written();
    let question = room.ask(Value::Null).unwrap();
    assert_eq!(question["into_default"], true);
    assert_eq!(room.yes(&question).unwrap()["state"], "merged");
}

#[test]
fn a_repository_that_rook_knows_nothing_of_is_refused_with_the_reason() {
    let room = Room::bare("pulls-unknown", Side::GitHub);
    room.publish();
    room.reset();
    fs::write(room.file("down"), "").unwrap();
    for refused in [room.ask(Value::Null), room.open(&room.wanted())] {
        let refused = refused.unwrap_err();
        assert_eq!(refused["kind"], "refused");
        assert_says(message(&refused), "has not reached Forgejo");
    }
    room.assert_nothing_written();
}

#[test]
fn the_rule_is_asked_again_at_the_moment_of_the_write() {
    let room = Room::on_github("pulls-rule-merge", true);
    let question = room.ask(Value::Null).unwrap();
    // The last read before the merge.
    let (repo, head) = (repo(), CommitId::parse(HEAD).unwrap());
    let statuses = Question::Statuses(&repo, &head);
    room.when_asked(statuses, &forgejo_gets_a_copy(&room));
    let refused = room.yes(&question).unwrap_err();
    assert_eq!(refused["kind"], "refused");
    assert_says(message(&refused), "promote");
    room.assert_nothing_written();
}

#[test]
fn the_rule_is_asked_again_before_an_opening_is_sent() {
    let room = Room::on_github("pulls-rule-open", true);
    // While Rook looks for an open one, after it asked the rule first.
    let repo = repo();
    let question = Question::Pulls(&repo, Which::Open);
    room.when_asked(question, &forgejo_gets_a_copy(&room));
    let refused = room.open(&room.wanted()).unwrap_err();
    assert_eq!(refused["kind"], "refused");
    assert_says(message(&refused), "promote");
    room.assert_nothing_written();
}

#[test]
fn a_remote_that_moves_while_rook_reads_gets_nothing() {
    let room = Room::on_forgejo("pulls-moved");
    let question = room.ask(Value::Null).unwrap();
    // The last read before the merge.
    let (repo, head) = (repo(), CommitId::parse(HEAD).unwrap());
    let moved = FORGE.replace("thing", "other");
    let change = format!(
        "git config --file '{}' remote.origin.url '{moved}'",
        room.repo.join(".git/config").display()
    );
    room.when_asked(Question::Statuses(&repo, &head), &change);
    let refused = room.yes(&question).unwrap_err();
    assert_eq!(refused["kind"], "ask_again");
    assert_says(message(&refused), "another repository");
    room.assert_nothing_written();
}

#[test]
fn a_lost_answer_to_a_merge_is_looked_up_and_never_repeated() {
    let room = Room::on_forgejo("pulls-lost-merge");
    let repo = repo();
    let file = room.answer(Side::Forgejo, Question::Pull(&repo, 7));
    let file = file.display();
    let mut merged = pull(Side::Forgejo);
    merged["state"] = json!("closed");
    merged["merged"] = json!(true);
    fs::write(room.file("merged.json"), merged.to_string()).unwrap();
    let is_merged = format!("cp '{}' '{file}'", room.file("merged.json").display());
    let mut closed = pull(Side::Forgejo);
    closed["state"] = json!("closed");
    fs::write(room.file("closed.json"), closed.to_string()).unwrap();
    let is_closed = format!("cp '{}' '{file}'", room.file("closed.json").display());
    let is_gone = format!("rm '{file}'");

    let endings = [
        // `curl`'s timeout, and a connection that broke.
        "echo 'curl: (28) Operation timed out' >&2; exit 28",
        "echo 'curl: (52) Empty reply from server' >&2; exit 52",
        "echo 'forgejo-api: HTTP 502' >&2; exit 1",
        "echo 'forgejo-api: HTTP 408' >&2; exit 1",
    ];
    let found = [
        (
            is_merged.as_str(),
            "merged",
            "says pull request #7 is merged",
        ),
        (":", "unknown", "still open"),
        (is_closed.as_str(), "unknown", "is closed"),
        (is_gone.as_str(), "unknown", "may or may not be merged"),
    ];
    for ending in endings {
        for (now, state, words) in found {
            room.reset();
            let question = room.ask(Value::Null).unwrap();
            room.on_write(&format!("{now}\n{ending}"));
            let answer = room.yes(&question).unwrap();
            assert_eq!(answer["state"], state, "{ending} {words}");
            let message = answer["message"].as_str().unwrap();
            assert_says(message, words);
            if state == "unknown" {
                let unsaid = "Forgejo did not say whether it merged pull request #7 (";
                assert_says(message, unsaid);
            }
            assert_eq!(room.writes(Side::Forgejo).len(), 1, "{ending} {words}");
        }
    }
}

#[test]
fn a_refusal_of_a_merge_is_shown_with_its_reason_and_without_secrets() {
    let room = Room::on_forgejo("pulls-refused-merge");
    let question = room.ask(Value::Null).unwrap();
    room.on_write(
        "echo '{\"message\":\"Not allowed by branch protection https://someone:hunter2@forge.example.com/x\"}'
echo 'forgejo-api: HTTP 405' >&2; exit 1",
    );
    let refused = room.yes(&question).unwrap_err();
    let words = message(&refused);
    assert_says(words, "Nothing was merged");
    assert_says(words, "HTTP 405");
    assert_says(words, "Not allowed by branch protection");
    assert!(!words.contains("hunter2"), "{words}");
    assert!(!words.contains("new commit"), "{words}");
    assert_eq!(refused["kind"], "other");
    assert_eq!(room.writes(Side::Forgejo).len(), 1);

    // The pull request can't be looked up afterwards, so nothing is claimed.
    room.reset();
    let question = room.ask(Value::Null).unwrap();
    room.on_write(&format!(
        "touch '{}'
echo 'forgejo-api: HTTP 409' >&2; exit 1",
        room.file("down").display()
    ));
    let refused = room.yes(&question).unwrap_err();
    assert_eq!(refused["kind"], "other");
    assert_says(message(&refused), "HTTP 409");
    assert!(!message(&refused).contains("new commit"), "{refused}");

    // The host refuses because the branch moved.
    room.reset();
    let question = room.ask(Value::Null).unwrap();
    let repo = repo();
    let file = room.answer(Side::Forgejo, Question::Pull(&repo, 7));
    let mut moved = pull(Side::Forgejo);
    moved["head"]["sha"] = json!(EARLIER);
    fs::write(room.file("moved.json"), moved.to_string()).unwrap();
    room.on_write(&format!(
        "cp '{}' '{}'
echo '{{\"message\":\"head out of date\"}}'
echo 'forgejo-api: HTTP 409' >&2; exit 1",
        room.file("moved.json").display(),
        file.display()
    ));
    let refused = room.yes(&question).unwrap_err();
    assert_says(message(&refused), "head out of date");
    assert_says(message(&refused), "new commit");
    assert_eq!(refused["kind"], "ask_again");

    // Someone else was quicker.
    room.reset();
    let question = room.ask(Value::Null).unwrap();
    let mut merged = pull(Side::Forgejo);
    merged["state"] = json!("closed");
    merged["merged"] = json!(true);
    fs::write(room.file("merged.json"), merged.to_string()).unwrap();
    room.on_write(&format!(
        "cp '{}' '{}'
echo 'forgejo-api: HTTP 405' >&2; exit 1",
        room.file("merged.json").display(),
        file.display()
    ));
    let answer = room.yes(&question).unwrap();
    assert_eq!(answer["state"], "merged");
    assert_says(answer["message"].as_str().unwrap(), "already");
}

#[test]
fn a_write_the_program_never_sent_is_told_as_nothing_done() {
    let room = Room::on_forgejo("pulls-unsent");
    let question = room.ask(Value::Null).unwrap();
    room.on_write("echo 'forgejo-api: no token file' >&2; exit 2");
    let refused = room.yes(&question).unwrap_err();
    assert_says(message(&refused), "Nothing was merged");
    assert_says(message(&refused), "not set up");
}

#[test]
fn an_opening_sends_the_texts_on_the_input_and_never_as_arguments() {
    let room = Room::on_forgejo("pulls-open");
    let mut wanted = room.wanted();
    wanted["title"] = json!("  --upload-pack=x; $(touch hacked) secret-title  ");
    wanted["description"] = json!("secret-words\nsecond line");
    let new = room.answering(&pull_json(Side::Forgejo, 9));
    room.on_write(&format!("{new}; exit 0"));
    let opened = room.open(&wanted).unwrap();
    assert_eq!(opened["state"], "opened");
    assert_eq!(opened["pull"]["number"], 9);
    assert_eq!(
        room.writes(Side::Forgejo),
        ["POST repos/someone/thing/pulls -"]
    );
    let expected = json!({
        "title": "--upload-pack=x; $(touch hacked) secret-title",
        "body": "secret-words\nsecond line",
        "head": "topic",
        "base": "main",
    });
    assert_eq!(room.sent(), expected);
    let calls = fs::read_to_string(room.file("calls.forgejo")).unwrap();
    assert!(!calls.contains("secret"), "{calls}");
}

#[test]
fn an_opening_never_pushes_and_needs_the_server_to_have_the_commit() {
    let room = Room::on_forgejo("pulls-unpushed");
    let at_server = || {
        let folder = room.s.root.join("servers/forgejo/someone/thing");
        let ask = ["-C", folder.to_str().unwrap(), "for-each-ref"];
        room.git(&ask)
    };
    let shown_before = room.wanted();
    room.commit("h");
    // Another branch on the server whose name only ends like this one's.
    room.git(&[
        "push",
        "--quiet",
        "origin",
        "HEAD:refs/other/refs/heads/topic",
    ]);
    let before = at_server();
    let refused = room.open(&room.wanted()).unwrap_err();
    assert_says(message(&refused), "push it first");
    assert_eq!(refused["kind"], "not_pushed");
    // Not what the owner saw.
    room.open(&shown_before).unwrap_err();

    room.git(&["switch", "--quiet", "--create", "new"]);
    let mut wanted = room.wanted();
    wanted["branch"] = json!(hex(b"new"));
    let refused = room.open(&wanted).unwrap_err();
    assert_says(message(&refused), "push it first");

    assert_eq!(at_server(), before);
    room.assert_nothing_written();
}

#[test]
fn an_opening_checks_its_texts_and_its_target() {
    let room = Room::on_forgejo("pulls-texts");
    let cases = [
        ("title", json!("  "), "needs a title"),
        ("title", json!("é".repeat(256)), "longer than 255"),
        (
            "description",
            json!("x".repeat(65_537)),
            "longer than 65536",
        ),
        (
            "target",
            json!(hex(b"origin/topic")),
            "choose another branch",
        ),
    ];
    // Not a branch of this host, as the branch list has them.
    let elsewhere: [&[u8]; 4] = [b"main", b"hub/main", b"origin/", b"origin/caf\xe9"];
    let elsewhere = elsewhere.map(hex);
    let elsewhere = elsewhere.into_iter().chain([String::new(), "main".into()]);
    let elsewhere = elsewhere.map(|id| ("target", json!(id), "choose a branch on Forgejo"));
    for (field, value, words) in cases.into_iter().chain(elsewhere) {
        let mut wanted = room.wanted();
        wanted[field] = value;
        let refused = room.open(&wanted).unwrap_err();
        assert_says(message(&refused), words);
    }
    room.assert_nothing_written();

    let mut wanted = room.wanted();
    wanted["title"] = json!("é".repeat(255));
    wanted["description"] = json!("é".repeat(65_536));
    let new = room.answering(&pull_json(Side::Forgejo, 9));
    room.on_write(&format!("{new}; exit 0"));
    assert_eq!(room.open(&wanted).unwrap()["state"], "opened");
}

#[test]
fn an_open_pull_request_of_the_branch_is_shown_instead_of_a_second() {
    let room = Room::on_forgejo("pulls-existing");
    let repo = repo();
    let mut from_fork = pull_json(Side::Forgejo, 3);
    from_fork["head"]["repo"]["full_name"] = json!("stranger/thing");
    let mut other_branch = pull_json(Side::Forgejo, 4);
    other_branch["head"]["ref"] = json!("other");
    let mut into_release = pull_json(Side::Forgejo, 5);
    into_release["base"]["ref"] = json!("release");
    let list = json!([from_fork, other_branch, into_release]);
    room.say(Side::Forgejo, Question::Pulls(&repo, Which::Open), &list);
    let found = room.open(&room.wanted()).unwrap();
    assert_eq!(found["state"], "existing");
    assert_eq!(found["pull"]["number"], 5);
    room.assert_nothing_written();
}

#[test]
fn a_list_too_long_to_check_opens_nothing() {
    let room = Room::on_forgejo("pulls-endless");
    let mut other = pull_json(Side::Forgejo, 4);
    other["head"]["ref"] = json!("other");
    fs::write(room.file("endless"), json!([other]).to_string()).unwrap();
    let refused = room.open(&room.wanted()).unwrap_err();
    assert_says(message(&refused), "too many");
    // One that is found needs no more looking.
    let ours = pull_json(Side::Forgejo, 5);
    fs::write(room.file("endless"), json!([ours]).to_string()).unwrap();
    assert_eq!(room.open(&room.wanted()).unwrap()["state"], "existing");
    room.assert_nothing_written();
}

#[test]
fn a_branch_whose_name_is_no_text_opens_nothing() {
    let room = Room::on_forgejo("pulls-odd-name");
    let name = OsStr::from_bytes(b"caf\xe9");
    let create = ["switch", "--quiet", "--create"].map(OsStr::new);
    room.git(&[create[0], create[1], create[2], name]);
    let push = ["push", "--quiet", "origin"].map(OsStr::new);
    room.git(&[push[0], push[1], push[2], name]);
    let mut wanted = room.wanted();
    wanted["branch"] = json!(hex(name.as_bytes()));
    let refused = room.open(&wanted).unwrap_err();
    assert_says(message(&refused), "not readable text");
    room.assert_nothing_written();
}

#[test]
fn a_token_for_another_repository_is_not_explained_as_a_change() {
    let pulls = Pulls::default();
    let state = |commit| State::new(&[("the commit", commit)]);
    let folder = Path::new("/one");
    let asked = pulls
        .confirmations
        .ask(folder, merge_action(), state("a"), "q".into())
        .unwrap();
    let other = Path::new("/other");
    let refused = pulls.confirmed(other, &asked.token, &state("b"));
    let refused = refused.unwrap_err();
    assert_eq!(refused.kind, ProblemKind::AskAgain);
    assert_says(&refused.message, "was for something else");
}

#[test]
fn two_clicks_at_once_open_one_pull_request() {
    let room = Room::on_forgejo("pulls-race");
    let repo = repo();
    let list = room.answer(Side::Forgejo, Question::Pulls(&repo, Which::Open));
    let new = pull_json(Side::Forgejo, 9);
    fs::write(room.file("listed.json"), json!([new]).to_string()).unwrap();
    // The host lists it only a while after the request came in.
    room.on_write(&format!(
        "sleep 2\ncp '{}' '{}'\n{}\nexit 0",
        room.file("listed.json").display(),
        list.display(),
        room.answering(&new)
    ));
    let mut arguments = json!({ "wanted": room.wanted() });
    arguments["repository"] = json!(room.id);
    arguments["host"] = json!("forgejo");
    let click = || {
        let (window, arguments) = (room.window.clone(), arguments.clone());
        std::thread::spawn(move || call(&window, "git_pull_open", arguments))
    };
    let both = [click(), click()];
    let mut states: Vec<String> = both
        .map(|click| click.join().unwrap().unwrap()["state"].to_string())
        .into();
    states.sort();
    assert_eq!(states, ["\"existing\"", "\"opened\""]);
    assert_eq!(room.writes(Side::Forgejo).len(), 1);
}

#[test]
fn a_merge_on_its_way_is_waited_for_and_never_sent_twice() {
    let room = Room::on_forgejo("pulls-merge-race");
    let repo = repo();
    let file = room.answer(Side::Forgejo, Question::Pull(&repo, 7));
    let mut merged = pull(Side::Forgejo);
    merged["state"] = json!("closed");
    merged["merged"] = json!(true);
    fs::write(room.file("merged.json"), merged.to_string()).unwrap();
    // The host calls it merged only once the test makes `go`.
    room.on_write(&format!(
        "{}\ncp '{}' '{}'",
        room.held(),
        room.file("merged.json").display(),
        file.display()
    ));
    let first = room.ask(Value::Null).unwrap();
    let arguments = json!({
        "repository": room.id,
        "host": "forgejo",
        "number": 7,
        "method": first["method"],
        "token": first["token"],
    });
    let window = room.window.clone();
    let click = std::thread::spawn(move || call(&window, "git_pull_merge", arguments));
    wait_for(&room.file("is-held"));
    // Asked again, and agreed to, while the first one is on its way.
    let second = room.ask(Value::Null).unwrap();
    let go = room.file("go");
    std::thread::spawn(move || {
        // Time for a second merge to go out, if nothing held it back.
        std::thread::sleep(Duration::from_millis(500));
        fs::write(go, "").unwrap();
    });
    let refused = room.yes(&second).unwrap_err();
    assert_says(message(&refused), "already merged");
    assert_eq!(click.join().unwrap().unwrap()["state"], "merged");
    assert_eq!(room.writes(Side::Forgejo).len(), 1);
}

#[test]
fn closing_during_a_merge_asks_first_as_during_a_push() {
    let room = Room::on_forgejo("pulls-close-merge");
    let question = room.ask(Value::Null).unwrap();
    room.on_write(&room.held());
    let arguments = json!({
        "number": 7,
        "method": question["method"],
        "token": question["token"],
    });
    close_while_sending(room, "git_pull_merge", arguments, "merge");
}

#[test]
fn closing_during_an_opening_asks_first_too() {
    let room = Room::on_forgejo("pulls-close-open");
    let answer = room.answering(&pull_json(Side::Forgejo, 9));
    room.on_write(&format!("{}\n{answer}", room.held()));
    let arguments = json!({ "wanted": room.wanted() });
    close_while_sending(room, "git_pull_open", arguments, "opening");
}

/// Presses the window's close button while `command` is sending, and once more
/// after it has ended.
fn close_while_sending(
    room: Room,
    command: &'static str,
    mut arguments: Value,
    kind: &'static str,
) {
    arguments["repository"] = json!(room.id);
    arguments["host"] = json!(room.side.word());
    let (is_sent, go) = (room.file("is-held"), room.file("go"));
    let Room {
        window, _app: app, ..
    } = room;
    let (tell, told) = mpsc::channel();
    let (asks, ended) = (tell.clone(), tell.clone());
    // The names the page listens for, as docs/rook-git.md has them.
    app.listen_any("rook://git-closing", move |_| asks.send("asks").unwrap());
    app.listen_any("rook://git-pulls", move |_| {
        let _ = ended.send("ended");
    });
    let (ready, is_ready) = mpsc::channel();
    let owner = std::thread::spawn(move || {
        let next = || told.recv_timeout(Duration::from_secs(20)).unwrap();
        is_ready.recv().unwrap();
        let sender = window.clone();
        let sending = std::thread::spawn(move || call(&sender, command, arguments));
        wait_for(&is_sent);
        window.close().unwrap();
        assert_eq!(next(), "asks");
        let what = call(&window, "git_pull_sending", json!({}));
        assert_eq!(what, Ok(json!(kind)));
        let is_pushing = call(&window, "git_is_pushing", json!({}));
        assert_eq!(is_pushing, Ok(json!(false)));
        fs::write(&go, "").unwrap();
        sending.join().unwrap().unwrap();
        assert_eq!(next(), "ended");
        let what = call(&window, "git_pull_sending", json!({}));
        assert_eq!(what, Ok(Value::Null));
        window.close().unwrap();
        assert_eq!(next(), "closes");
    });
    app.run_return(move |_, event| match event {
        RunEvent::Ready => ready.send(()).unwrap(),
        RunEvent::Exit => drop(tell.send("closes")),
        _ => {}
    });
    owner.join().unwrap();
}

#[test]
fn a_lost_answer_to_an_opening_is_looked_up_and_never_repeated() {
    let room = Room::on_forgejo("pulls-lost-open");
    let repo = repo();
    let list = room.answer(Side::Forgejo, Question::Pulls(&repo, Which::Open));
    let list = list.display();
    let new = json!([pull_json(Side::Forgejo, 9)]);
    fs::write(room.file("listed.json"), new.to_string()).unwrap();
    let is_listed = format!("cp '{}' '{list}'", room.file("listed.json").display());
    let is_unreadable = format!("rm '{list}'");
    let found = [
        (is_listed.as_str(), "existing", ""),
        (":", "unknown", "It may still appear"),
        (is_unreadable.as_str(), "unknown", "may or may not be open"),
    ];
    let endings = [
        "echo 'curl: (28) Operation timed out' >&2; exit 28",
        "echo 'forgejo-api: HTTP 500' >&2; exit 1",
        // Done, and the answer is cut off.
        "echo '{\"number\":'; exit 0",
    ];
    for ending in endings {
        for (now, state, words) in found {
            room.reset();
            room.on_write(&format!("{now}\n{ending}"));
            let answer = room.open(&room.wanted()).unwrap();
            assert_eq!(answer["state"], state, "{ending} {words}");
            if state == "unknown" {
                let message = answer["message"].as_str().unwrap();
                assert_says(message, words);
                let unsaid = "Forgejo did not say whether it opened the pull request (";
                assert_says(message, unsaid);
            }
            assert_eq!(room.writes(Side::Forgejo).len(), 1, "{ending} {words}");
        }
    }
}

#[test]
fn a_refused_opening_says_why_or_shows_the_one_that_is_there() {
    let room = Room::on_github("pulls-refused-open", true);
    room.on_write(
        "echo '{\"message\":\"Validation Failed\",\"errors\":[{\"message\":\"No commits between main and topic\"}]}'
echo 'gh: Validation Failed (HTTP 422)' >&2; exit 1",
    );
    let refused = room.open(&room.wanted()).unwrap_err();
    let words = message(&refused);
    assert_says(words, "Nothing was opened");
    assert_says(words, "No commits between main and topic");

    let repo = repo();
    let list = room.answer(Side::GitHub, Question::Pulls(&repo, Which::Open));
    let new = json!([pull_json(Side::GitHub, 9)]);
    fs::write(room.file("listed.json"), new.to_string()).unwrap();
    room.on_write(&format!(
        "cp '{}' '{}'\necho 'gh: already exists (HTTP 422)' >&2; exit 1",
        room.file("listed.json").display(),
        list.display()
    ));
    let found = room.open(&room.wanted()).unwrap();
    assert_eq!(found["state"], "existing");
    assert_eq!(found["pull"]["number"], 9);
    assert_eq!(room.writes(Side::GitHub).len(), 2);
}

#[test]
fn a_github_check_run_counts_too() {
    let room = Room::on_github("pulls-runs", true);
    let question = room.ask(Value::Null).unwrap();
    let (repo, head) = (repo(), CommitId::parse(HEAD).unwrap());
    let runs = runs_json(&[run_json(1, "build", "in_progress", None)]);
    room.say(Side::GitHub, Question::CheckRuns(&repo, &head), &runs);
    let refused = room.yes(&question).unwrap_err();
    assert_says(message(&refused), "the checks");
    room.assert_nothing_written();
}
