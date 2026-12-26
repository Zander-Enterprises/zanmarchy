//! The commands of the sync control and the branch menu, as the page calls
//! them, on made-up repositories. A stand-in `ssh` runs the servers' side on
//! this PC, so nothing uses the network.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use serde_json::{Value, json};
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::{App, Listener, WebviewWindow};

use super::super::read::hex;
use super::super::screen::{self, id_of};
use super::super::test_repo::{TestRepo, script, wait_for};
use super::super::works::CLOSE_LIMIT;
use super::*;
use crate::tests::{call, main_window};

const FORGE: &str = "ssh://git@forge.example.com:2222";
const HUB: &str = "git@github.com:";

/// The repository `mine` on `main`, with `origin` on Forgejo, which has the
/// same commit.
struct Room {
    window: WebviewWindow<MockRuntime>,
    app: App<MockRuntime>,
    events: Receiver<Value>,
    /// The time that `Closing` sees. It stands still.
    clock: Arc<Mutex<Instant>>,
    id: String,
    repo: PathBuf,
    s: TestRepo,
}

impl Room {
    fn new(name: &str) -> Room {
        let mut s = TestRepo::new(name);
        stand_in_servers(&mut s);
        let projects = s.root.join("home/Documents/Projects");
        fs::create_dir_all(projects.join("mine")).unwrap();
        let repo = projects.join("mine").canonicalize().unwrap();
        let (root, git) = (s.root.clone(), Arc::clone(&s.git));
        let desk = Desk::new(move || Ok(screen::tests::tools(&root, &git)));
        let clock = Arc::new(Mutex::new(Instant::now()));
        let shown = Arc::clone(&clock);
        let app = mock_builder()
            .plugin(screen::plugin_with(desk))
            .plugin(plugin_with(Closing::new(move || *shown.lock().unwrap())))
            .plugin(crate::editor::app::plugin())
            .plugin(crate::git::changes::plugin())
            .plugin(crate::git::history::plugin())
            .invoke_handler(tauri::generate_handler![
                crate::git::changes::git_changes_open,
                crate::git::history::git_history_look,
                crate::git::screen::git_ask_forgejo,
                crate::git::screen::git_confirm_github_only,
                crate::git::screen::git_look,
                crate::git::exchange::git_sync_look,
                crate::git::exchange::git_sync_fetch,
                crate::git::exchange::git_sync_pull,
                crate::git::exchange::git_sync_ask_pull,
                crate::git::exchange::git_sync_push,
                crate::git::exchange::git_sync_ask_force,
                crate::git::exchange::git_sync_force_push,
                crate::git::exchange::git_sync_stop,
                crate::git::exchange::git_branches,
                crate::git::exchange::git_branch_switch,
                crate::git::exchange::git_branch_create,
                crate::git::exchange::git_branch_ask_delete,
                crate::git::exchange::git_branch_delete,
                crate::git::exchange::git_branch_stop,
                crate::git::closing::git_is_pushing,
                crate::git::closing::git_close_rook,
                crate::editor::app::editor_unsaved,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let (seen, events) = mpsc::channel();
        // The name the page listens for, as docs/rook-git.md has it.
        app.listen_any("rook://git-sync", move |event| {
            let _ = seen.send(serde_json::from_str(event.payload()).unwrap());
        });
        let room = Room {
            window: main_window(&app),
            app,
            events,
            clock,
            id: id_of(&repo),
            repo,
            s,
        };
        room.git(&["init", "--quiet"]);
        room.commit("f");
        room.server("forge");
        room.remote("origin", FORGE, "forge");
        room.git(&["push", "--quiet", "origin", "main"]);
        room.call("git_ask_forgejo", json!({})).unwrap();
        room
    }

    /// The same, on the new branch `topic`, which Forgejo has too.
    fn on_topic(name: &str) -> Room {
        let room = Room::new(name);
        room.git(&["switch", "--quiet", "--create", "topic"]);
        room.fetch();
        room.press("git_sync_push").unwrap();
        room
    }

    /// The same, but `origin` is on GitHub, which has no branch yet.
    fn github_only(name: &str) -> Room {
        let room = Room::new(name);
        room.server("hub");
        let config = room.repo.join(".git/config");
        let text = fs::read_to_string(&config).unwrap();
        let text = text.replace(FORGE, HUB).replace("/forge/", "/hub/");
        fs::write(&config, text).unwrap();
        room.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
        room
    }

    /// `github_only`, and GitHub has one more commit. The owner's answer that
    /// Forgejo has no copy is kept if `is_confirmed`.
    fn behind_github(name: &str, is_confirmed: bool) -> Room {
        let room = Room::github_only(name);
        room.git(&["push", "--quiet", "origin", "main"]);
        room.someone_pushes_to("hub", "a", "main");
        if is_confirmed {
            let view = room.call("git_look", json!({})).unwrap();
            let asked = &view["repositories"][0]["to_confirm"];
            let confirmed = room.call("git_confirm_github_only", json!({ "asked": asked }));
            confirmed.unwrap();
        }
        room
    }

    /// Pulls from GitHub what `look` shows.
    fn pull_from_github(&self, look: &Value, token: &Value) -> Result<Value, Value> {
        let mut arguments = pressed(look, "github");
        arguments["token"] = token.clone();
        self.call("git_sync_pull", arguments)
    }

    /// Fetches from GitHub, and looks.
    fn look_at_github(&self) -> Value {
        let github = || json!({ "host": "github" });
        self.call("git_sync_fetch", github()).unwrap();
        self.call("git_sync_look", github()).unwrap()
    }

    /// The server refused a push of `topic`, and Rook fetched after that.
    fn refused(name: &str) -> Room {
        let room = Room::on_topic(name);
        room.someone_pushes("theirs", "topic");
        room.commit("ours");
        let refused = room.press("git_sync_push").unwrap_err();
        let message = refused["message"].as_str().unwrap();
        assert!(message.contains("commits on this branch"), "{message}");
        room.fetch();
        room
    }

    fn git(&self, words: &[&'static str]) {
        // Git itself, since Rook's runner takes no plain `push`.
        let env = [
            ("HOME", self.s.root.join("home")),
            ("GIT_CONFIG_NOSYSTEM", "1".into()),
            // Beats every other setting, so no real server can be reached.
            ("GIT_SSH_COMMAND", self.s.root.join("bin/ssh")),
            ("GIT_SSH_VARIANT", "ssh".into()),
        ];
        let done = std::process::Command::new("git")
            .current_dir(&self.repo)
            .envs(env)
            .args(words)
            .output()
            .unwrap();
        assert!(done.status.success(), "{words:?}: {done:?}");
    }

    fn commit(&self, file: &str) {
        fs::write(self.repo.join(file), "ours\n").unwrap();
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message=ours"]);
    }

    fn server(&self, name: &str) {
        let folder = self.s.root.join(name).join("Thing");
        fs::create_dir_all(&folder).unwrap();
        self.s.try_git_in(&folder, &["init", "--quiet"]).unwrap();
        let config = folder.join(".git/config");
        let text = fs::read_to_string(&config).unwrap();
        let more = "[receive]\n\tdenyCurrentBranch = ignore\n\tautogc = false\n";
        fs::write(config, text + more).unwrap();
    }

    fn remote(&self, name: &str, host: &str, server: &str) {
        let config = self.repo.join(".git/config");
        let text = fs::read_to_string(&config).unwrap();
        let root = self.s.root.display();
        let more = format!(
            "[remote \"{name}\"]\n\turl = {host}{root}/{server}/Thing\n\tfetch = +refs/heads/*:refs/remotes/{name}/*\n"
        );
        fs::write(config, text + &more).unwrap();
    }

    /// Someone else's new commit on this branch on Forgejo.
    fn someone_pushes(&self, file: &str, branch: &'static str) {
        self.someone_pushes_to("forge", file, branch);
    }

    fn someone_pushes_to(&self, server: &str, file: &str, branch: &'static str) {
        let server = self.s.root.join(server).join("Thing");
        let at = |words: &[&'static str]| {
            self.s.try_git_in(&server, words).unwrap();
        };
        at(&["switch", "--quiet", "--discard-changes", branch]);
        fs::write(server.join(file), "theirs\n").unwrap();
        at(&["add", "--all"]);
        at(&["commit", "--quiet", "--message=theirs"]);
        at(&["switch", "--quiet", "--discard-changes", "main"]);
    }

    /// Calls `command` for this repository, on Forgejo unless said otherwise.
    fn call(&self, command: &str, mut arguments: Value) -> Result<Value, Value> {
        arguments["repository"] = json!(self.id);
        if arguments["host"].is_null() {
            arguments["host"] = json!("forgejo");
        }
        call(&self.window, command, arguments)
    }

    fn look(&self) -> Value {
        self.call("git_sync_look", json!({})).unwrap()
    }

    /// Calls `command` as the page does for a button: with the branch and commit
    /// that a look shows now.
    fn press(&self, command: &str) -> Result<Value, Value> {
        self.press_on(command, &self.look(), "forgejo")
    }

    fn press_on(&self, command: &str, look: &Value, host: &str) -> Result<Value, Value> {
        self.call(command, pressed(look, host))
    }

    /// The commit of `branch` on Forgejo.
    fn on_server(&self, branch: &'static str) -> String {
        let server = self.s.root.join("forge/Thing");
        let out = self.s.try_git_in(&server, &["rev-parse", branch]);
        String::from_utf8(out.unwrap().stdout).unwrap()
    }

    /// Calls `command` as `press` does, and returns once `started` exists.
    fn press_until(
        &self,
        command: &'static str,
        started: &str,
    ) -> std::thread::JoinHandle<Result<Value, Value>> {
        let window = self.window.clone();
        let mut arguments = pressed(&self.look(), "forgejo");
        arguments["repository"] = json!(self.id);
        let running = std::thread::spawn(move || call(&window, command, arguments));
        wait_for(&self.s.root.join(started));
        running
    }

    /// `topic` lacks one commit of Forgejo's. Its file goes through a filter
    /// that creates `started` and then waits for `go`.
    fn behind_a_slow_filter(name: &str) -> Room {
        let room = Room::on_topic(name);
        room.someone_pushes("z.slow", "topic");
        room.fetch();
        let attributes = room.repo.join(".git/info/attributes");
        fs::create_dir_all(attributes.parent().unwrap()).unwrap();
        fs::write(attributes, "*.slow filter=slow\n").unwrap();
        let root = room.s.root.display();
        let body = format!(
            "echo > '{root}/started'\nwhile [ ! -e '{root}/go' ]; do sleep 0.05; done\ncat"
        );
        let smudge = room.s.script("smudge", &body);
        room.s.global_config(&format!(
            "[filter \"slow\"]\n\tsmudge = '{}'\n\tclean = cat\n\trequired = true\n",
            smudge.display()
        ));
        room
    }

    fn step(&self) -> Value {
        self.look()["step"].clone()
    }

    fn fetch(&self) {
        self.call("git_sync_fetch", json!({})).unwrap();
    }

    fn branches(&self) -> Vec<String> {
        let found = self.call("git_branches", json!({})).unwrap();
        let found = found["branches"].as_array().unwrap();
        let names = found.iter().map(|one| one["name"]["shown"].as_str());
        names.map(|name| name.unwrap().to_string()).collect()
    }

    fn on_branch(&self, command: &str, branch: &str, token: &Value) -> Result<Value, Value> {
        let branch = hex(branch.as_bytes());
        self.call(command, json!({ "branch": branch, "token": token }))
    }

    /// Runs `command` and returns once the stand-in `ssh` hangs in it.
    fn hang_in(&self, command: &'static str) -> std::thread::JoinHandle<Result<Value, Value>> {
        self.flag("hangs");
        self.press_until(command, "waiting")
    }

    fn flag(&self, name: &str) {
        fs::write(self.s.root.join(name), "").unwrap();
    }

    fn unflag(&self, name: &str) {
        fs::remove_file(self.s.root.join(name)).unwrap();
    }

    fn connected(&self) -> bool {
        self.s.root.join("connected").exists()
    }

    fn locks(&self) -> Vec<PathBuf> {
        locks_in(&self.repo)
    }
}

fn locks_in(repo: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![repo.join(".git")];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|end| end == "lock") {
                found.push(path);
            }
        }
    }
    found
}

fn stand_in_servers(s: &mut TestRepo) {
    let bin = s.stand_ins();
    let root = s.root.display();
    script(
        &bin.join("ssh"),
        &format!(
            r#"for last; do :; done
case " $* " in
*" -G "*github.com*) echo "hostname github.com"; exit ;;
*" -G "*) echo "hostname forge.example.com"; exit ;;
esac
touch '{root}/connected'
if [ -e '{root}/offline' ]; then
    echo "ssh: connect to host forge.example.com port 2222: Connection timed out" >&2
    echo "fatal: Could not read from remote repository." >&2
    exit 255
fi
if [ -e '{root}/hangs' ]; then
    touch '{root}/waiting'
    sleep 60
fi
exec sh -c "$last""#
        ),
    );
    script(
        &bin.join("forgejo-api"),
        &format!(
            r#"[ -e '{root}/down' ] && {{ echo "cannot connect" >&2; exit 1; }}
[ -e '{root}/signed-out' ] && {{ echo "forgejo-api: HTTP 401" >&2; exit 1; }}
name=other
[ -e '{root}/has-a-copy' ] && name=Thing
case "$2" in
*page=1) echo '{{"data":[{{"name":"'$name'","ssh_url":"{FORGE}/o/'$name'.git"}}]}}' ;;
*) echo '{{"data":[]}}' ;;
esac"#
        ),
    );
}

/// What a button sends after `look`.
fn pressed(look: &Value, host: &str) -> Value {
    json!({ "host": host, "branch": look["branch"]["id"], "commit": look["commit"] })
}

fn message_of(answer: Result<Value, Value>) -> String {
    let error = answer.unwrap_err();
    error["message"].as_str().unwrap().to_string()
}

/// Without a page.
fn exchange_alone() -> Arc<Exchange> {
    Arc::new(Exchange::new(|_| {}, |_| {}, Closing::new(Instant::now)))
}

fn facts(ahead: u32, behind: u32) -> Facts {
    Facts {
        has_commits: true,
        unfinished: None,
        has_branch: true,
        is_fresh: true,
        is_mirror: false,
        no_push: None,
        distance: Some(Distance { ahead, behind }),
    }
}

#[test]
fn each_state_has_one_next_step() {
    let no = || Some("the rule says no".to_string());
    let not_allowed = || Step::NotAllowed {
        reason: "the rule says no".into(),
    };
    let push = |commits| Step::Push { commits };
    let both = |no_push| Step::BothSides {
        here: 2,
        there: 3,
        no_push,
    };
    let cases = [
        (facts(0, 0), Step::NothingToDo),
        (facts(2, 0), push(Some(2))),
        (facts(0, 3), Step::Pull { commits: 3 }),
        (facts(2, 3), both(None)),
        (
            Facts {
                no_push: no(),
                ..facts(2, 3)
            },
            both(no()),
        ),
        // Before "no branch": a rebase is on none.
        (
            Facts {
                unfinished: Some(Operation::Rebase),
                has_branch: false,
                ..facts(2, 3)
            },
            Step::Unfinished {
                operation: "rebase".into(),
            },
        ),
        (
            Facts {
                distance: None,
                ..facts(0, 0)
            },
            push(None),
        ),
        (
            Facts {
                is_fresh: false,
                ..facts(2, 3)
            },
            Step::Fetch,
        ),
        (
            Facts {
                has_branch: false,
                is_fresh: false,
                ..facts(2, 0)
            },
            Step::NoBranch,
        ),
        (
            Facts {
                has_commits: false,
                has_branch: false,
                ..facts(0, 0)
            },
            Step::NoCommits,
        ),
        // The rule's no takes the place of a push only.
        (
            Facts {
                no_push: no(),
                ..facts(2, 0)
            },
            not_allowed(),
        ),
        (
            Facts {
                no_push: no(),
                distance: None,
                ..facts(0, 0)
            },
            not_allowed(),
        ),
        (
            Facts {
                no_push: no(),
                ..facts(0, 0)
            },
            Step::NothingToDo,
        ),
        (
            Facts {
                no_push: no(),
                ..facts(0, 3)
            },
            Step::Pull { commits: 3 },
        ),
        // Nothing is pulled from GitHub's copy of a Forgejo repository.
        (
            Facts {
                no_push: no(),
                is_mirror: true,
                ..facts(0, 3)
            },
            not_allowed(),
        ),
    ];
    for (number, (facts, expected)) in cases.into_iter().enumerate() {
        assert_eq!(next_step(facts), expected, "case {number}");
    }
}

#[test]
fn a_name_is_taken_by_its_bytes() {
    assert_eq!(name_of("c3bc2f61").unwrap().bytes(), "ü/a".as_bytes());
    for bad in ["", "6", "616", "6g", "+f", "ü"] {
        assert!(name_of(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_command_to_copy_holds_only_plain_names() {
    let expected = "~/apps/promote/promote Paper-Planet_2.0";
    assert_eq!(
        promote_command("Paper-Planet_2.0").as_deref(),
        Some(expected)
    );
    for bad in ["", "-x", "a b", "a;b", "$(a)", "ü", "a\nb"] {
        assert_eq!(promote_command(bad), None, "{bad}");
    }
}

#[test]
fn the_step_follows_what_happens_on_both_sides() {
    let room = Room::new("exchange-steps");
    // Nothing is counted before Rook has looked at the server.
    let look = room.look();
    assert_eq!(look["step"], json!({ "kind": "fetch" }));
    assert_eq!(look["branch"]["shown"], "main");
    assert_eq!(look["promote"], Value::Null);
    room.fetch();
    let look = room.look();
    assert_eq!(look["step"], json!({ "kind": "nothing_to_do" }));
    assert!(look["last_fetch"].as_i64().unwrap() > 1_700_000_000);

    room.git(&["switch", "--quiet", "--create", "topic"]);
    assert_eq!(room.step(), json!({ "kind": "push", "commits": null }));
    let pushed = room.press("git_sync_push").unwrap();
    assert_eq!(pushed["now_follows"], true);
    room.commit("a");
    assert_eq!(room.step(), json!({ "kind": "push", "commits": 1 }));
    room.press("git_sync_push").unwrap();
    assert_eq!(room.step(), json!({ "kind": "nothing_to_do" }));

    room.someone_pushes("b", "topic");
    room.fetch();
    assert_eq!(room.step(), json!({ "kind": "pull", "commits": 1 }));
    let pulled = room.press("git_sync_pull").unwrap();
    assert_eq!(pulled["moved"]["commits"], 1);

    room.someone_pushes("c", "topic");
    room.commit("d");
    room.press("git_sync_pull").unwrap_err();
    let look = room.look();
    let both = json!({ "kind": "both_sides", "here": 1, "there": 1, "no_push": null });
    assert_eq!(look["step"], both);
    assert_eq!(look["theirs"]["shown"], "origin/topic");
    // No normal push was refused, so there is no force-push either.
    assert_eq!(look["force"], Value::Null);
    let refused = room.call("git_sync_ask_force", json!({})).unwrap_err();
    let message = refused["message"].as_str().unwrap();
    assert!(message.contains("Push normally first"), "{message}");

    room.git(&["switch", "--quiet", "--detach"]);
    assert_eq!(room.step(), json!({ "kind": "no_branch" }));
}

#[test]
fn an_unfinished_merge_comes_before_every_exchange() {
    let room = Room::refused("exchange-unfinished");
    room.git(&["merge", "--quiet", "--no-commit", "origin/topic"]);
    let look = room.look();
    let unfinished = json!({ "kind": "unfinished", "operation": "merge" });
    assert_eq!(look["step"], unfinished);
    assert_eq!(look["force"], Value::Null);
}

/// The way from an amended commit to a force-push, with no step left out.
#[test]
fn a_commit_that_was_pushed_and_then_amended_can_be_replaced_after_a_refusal() {
    let room = Room::on_topic("exchange-amended");
    room.commit("a");
    room.press("git_sync_push").unwrap();
    room.git(&["commit", "--quiet", "--amend", "--message=better"]);
    room.fetch();
    let look = room.look();
    let both = json!({ "kind": "both_sides", "here": 1, "there": 1, "no_push": null });
    assert_eq!(look["step"], both);
    assert_eq!(look["force"], Value::Null);

    let refused = message_of(room.press("git_sync_push"));
    assert!(refused.contains("Fetch first"), "{refused}");
    assert_eq!(room.step(), json!({ "kind": "fetch" }));
    room.fetch();
    assert_eq!(room.look()["force"], json!({ "never": null }));
    let asked = room.call("git_sync_ask_force", json!({})).unwrap();
    assert_eq!(asked["lost"], 1);
    let token = json!({ "token": asked["token"] });
    room.call("git_sync_force_push", token).unwrap();
    assert_eq!(room.step(), json!({ "kind": "nothing_to_do" }));
}

#[test]
fn a_yes_never_replaces_what_someone_pushed_after_the_question() {
    let room = Room::refused("exchange-moved");
    let asked = room.call("git_sync_ask_force", json!({})).unwrap();
    room.someone_pushes("newer", "topic");
    let before = room.on_server("topic");
    let token = json!({ "token": asked["token"] });
    let refused = message_of(room.call("git_sync_force_push", token));
    assert!(refused.contains("Someone pushed"), "{refused}");
    assert_eq!(room.on_server("topic"), before);
    assert_eq!(room.step(), json!({ "kind": "fetch" }));
}

#[test]
fn a_force_push_is_offered_after_a_refused_push_and_asks_again_on_a_change() {
    let room = Room::refused("exchange-force");
    let look = room.look();
    assert_eq!(look["step"]["kind"], "both_sides");
    assert_eq!(look["force"], json!({ "never": null }));
    let asked = room.call("git_sync_ask_force", json!({})).unwrap();
    assert_eq!(asked["lost"], 1);

    // The owner is asked again when the server has got one more.
    room.someone_pushes("more", "topic");
    room.fetch();
    let force = |asked: &Value| {
        let token = json!({ "token": asked["token"] });
        room.call("git_sync_force_push", token)
    };
    assert_eq!(force(&asked).unwrap_err()["kind"], "ask_again");
    let asked = room.call("git_sync_ask_force", json!({})).unwrap();
    assert_eq!(asked["lost"], 2);
    force(&asked).unwrap();
    let look = room.look();
    assert_eq!(look["step"], json!({ "kind": "nothing_to_do" }));
    // A yes counts once.
    assert!(force(&asked).is_err());
}

#[test]
fn a_new_commit_takes_the_offer_away() {
    let room = Room::refused("exchange-force-commit");
    room.commit("newer");
    let look = room.look();
    assert_eq!(look["step"]["kind"], "both_sides");
    assert_eq!(look["force"], Value::Null);
}

#[test]
fn the_default_branch_is_never_offered_a_force_push() {
    let room = Room::new("exchange-force-default");
    room.fetch();
    room.someone_pushes("theirs", "main");
    room.commit("ours");
    room.press("git_sync_push").unwrap_err();
    // What Rook last saw is out of date now, and it says so.
    assert_eq!(room.step(), json!({ "kind": "fetch" }));
    room.fetch();
    let never = room.look()["force"]["never"].to_string();
    assert!(never.contains("default branch"), "{never}");
    room.call("git_sync_ask_force", json!({})).unwrap_err();
}

/// The server may name its default branch later, so that is asked again.
#[test]
fn a_default_branch_that_the_server_did_not_name_is_no_lasting_reason() {
    let room = Room::on_topic("exchange-force-unknown");
    room.someone_pushes("theirs", "topic");
    room.commit("ours");
    let server = room.s.root.join("forge/Thing");
    let name_default = |branch: &'static str| {
        let words = ["symbolic-ref", "HEAD", branch];
        room.s.try_git_in(&server, &words).unwrap();
    };
    name_default("refs/heads/not-there");
    room.press("git_sync_push").unwrap_err();
    room.fetch();
    assert_eq!(room.look()["force"], json!({ "never": null }));
    let refused = message_of(room.call("git_sync_ask_force", json!({})));
    assert!(refused.contains("did not say which branch"), "{refused}");

    name_default("refs/heads/main");
    let asked = room.call("git_sync_ask_force", json!({})).unwrap();
    assert_eq!(asked["lost"], 1);
}

/// The second server has the same branches as the one that refused.
#[test]
fn a_refused_push_counts_only_for_the_address_that_refused_it() {
    let room = Room::refused("exchange-force-address");
    room.server("second");
    let config = room.repo.join(".git/config");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(&config, text.replace("/forge/", "/second/")).unwrap();
    let theirs = "refs/remotes/origin/topic:refs/heads/topic";
    room.git(&["push", "--quiet", "origin", "main", theirs]);
    room.fetch();
    let look = room.look();
    assert_eq!(look["step"]["kind"], "both_sides");
    assert_eq!(look["force"], Value::Null);
    let refused = message_of(room.call("git_sync_ask_force", json!({})));
    assert!(refused.contains("Push normally first"), "{refused}");
}

/// The second server's branch is where the first one's was, so only the noted
/// address tells them apart.
#[test]
fn a_yes_to_a_force_push_does_not_follow_the_remote_to_another_address() {
    let room = Room::refused("exchange-yes-address");
    let asked = room.call("git_sync_ask_force", json!({})).unwrap();
    room.server("second");
    let config = room.repo.join(".git/config");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(&config, text.replace("/forge/", "/second/")).unwrap();
    let theirs = "refs/remotes/origin/topic:refs/heads/topic";
    room.git(&["push", "--quiet", "origin", "main", theirs]);
    let second = room.s.root.join("second/Thing");
    let there = || {
        let out = room.s.try_git_in(&second, &["rev-parse", "topic"]);
        out.unwrap().stdout
    };
    let before = there();
    let token = json!({ "token": asked["token"] });
    let refused = message_of(room.call("git_sync_force_push", token));
    assert!(refused.starts_with("Nothing was replaced."), "{refused}");
    let why = "your branch or the remote may have changed since then. Push normally first.";
    assert!(refused.ends_with(why), "{refused}");
    assert_eq!(there(), before);
}

#[test]
fn a_yes_to_a_force_push_does_not_follow_the_remote_to_another_name() {
    let room = Room::refused("exchange-yes-name");
    let asked = room.call("git_sync_ask_force", json!({})).unwrap();
    room.git(&["remote", "rename", "origin", "other"]);
    let before = room.on_server("topic");
    let token = json!({ "token": asked["token"] });
    let refused = message_of(room.call("git_sync_force_push", token));
    assert!(refused.contains("Push normally first"), "{refused}");
    assert_eq!(room.on_server("topic"), before);
}

#[test]
fn a_force_push_without_a_refused_push_is_refused() {
    let room = Room::on_topic("exchange-force-unasked");
    let token = json!({ "token": "made-up" });
    let refused = message_of(room.call("git_sync_force_push", token));
    assert!(refused.contains("Push normally first"), "{refused}");
}

/// The name of a remote can be an address with a token in it.
#[test]
fn a_pushs_answer_does_not_name_the_remote() {
    let room = Room::on_topic("exchange-pushed");
    room.commit("a");
    let pushed = room.press("git_sync_push").unwrap();
    assert_eq!(pushed["branch"]["shown"], "topic");
    assert_eq!(pushed.get("remote"), None);
}

#[test]
fn a_push_that_was_stopped_is_followed_by_a_fetch() {
    let room = Room::on_topic("exchange-stop-push");
    room.commit("a");
    let running = room.hang_in("git_sync_push");
    let now = room.look()["running"].clone();
    let push = json!({ "host": "forgejo", "doing": "push", "can_stop": true });
    assert_eq!(now, push);
    // One at a time.
    let busy = room.call("git_sync_fetch", json!({})).unwrap_err();
    assert!(busy["message"].as_str().unwrap().contains("still running"));
    assert_eq!(room.call("git_sync_stop", json!({})), Ok(json!(true)));
    let message = running.join().unwrap().unwrap_err()["message"].to_string();
    assert!(message.contains("may have taken it"), "{message}");
    let look = room.look();
    assert_eq!(look["step"], json!({ "kind": "fetch" }));
    assert_eq!(look["running"], Value::Null);
    assert_eq!(room.locks(), Vec::<PathBuf>::new());
    assert_eq!(room.call("git_sync_stop", json!({})), Ok(json!(false)));
}

#[test]
fn a_stopped_fetch_is_said_to_be_stopped() {
    let room = Room::new("exchange-stop-fetch");
    let running = room.hang_in("git_sync_fetch");
    // A branch can be made meanwhile, and Stop is not about that.
    let name = json!({ "name": "topic", "start": null });
    room.call("git_branch_create", name).unwrap();
    assert_eq!(room.call("git_branch_stop", json!({})), Ok(json!(false)));
    room.call("git_sync_stop", json!({})).unwrap();
    assert_eq!(running.join().unwrap().unwrap_err()["kind"], "stopped");
    assert_eq!(room.step(), json!({ "kind": "fetch" }));
}

#[test]
fn closing_rook_stops_git_and_leaves_no_lock() {
    for command in ["git_sync_fetch", "git_sync_pull", "git_sync_push"] {
        let room = Room::on_topic("exchange-close");
        room.commit("a");
        let running = room.hang_in(command);
        let started = Instant::now();
        let exchange = Arc::clone(&room.app.state::<Arc<Exchange>>());
        exchange.shut();
        assert!(started.elapsed() < CLOSE_LIMIT, "{command}");
        assert!(exchange.now().works.is_empty(), "{command}");
        assert_eq!(room.locks(), Vec::<PathBuf>::new(), "{command}");
        running.join().unwrap().unwrap_err();
        assert!(message_of(room.press(command)).contains("closing"));
    }
}

#[test]
fn a_push_is_only_for_the_branch_and_commit_that_the_button_showed() {
    let room = Room::on_topic("exchange-shown-push");
    room.commit("a");
    let look = room.look();
    let on_server = || (room.on_server("main"), room.on_server("topic"));
    let before = on_server();
    let push = || message_of(room.press_on("git_sync_push", &look, "forgejo"));

    // Only from here on, so that a push of `main` would arrive.
    room.git(&["switch", "--quiet", "main"]);
    room.commit("on-main");
    assert!(push().contains("not the one"), "another branch");
    assert_eq!(on_server(), before);
    assert_eq!(room.step(), json!({ "kind": "push", "commits": 1 }));

    room.git(&["switch", "--quiet", "topic"]);
    room.commit("b");
    assert!(push().contains("not the one"), "another commit");
    assert_eq!(on_server(), before);
    assert_eq!(room.step(), json!({ "kind": "push", "commits": 2 }));
}

#[test]
fn a_pull_is_only_for_the_branch_and_commit_that_the_button_showed() {
    let room = Room::on_topic("exchange-shown-pull");
    room.someone_pushes("a", "topic");
    room.someone_pushes("b", "main");
    room.fetch();
    let look = room.look();
    let pull = || message_of(room.press_on("git_sync_pull", &look, "forgejo"));
    room.git(&["switch", "--quiet", "main"]);
    assert!(pull().contains("not the one"), "another branch");
    assert!(!room.repo.join("b").exists());
    room.git(&["switch", "--quiet", "topic"]);
    room.commit("ours");
    assert!(pull().contains("not the one"), "another commit");
}

#[test]
fn stop_does_not_reach_a_pull_that_replaces_files() {
    let room = Room::behind_a_slow_filter("exchange-stop-pull");
    let pulling = room.press_until("git_sync_pull", "started");
    assert_eq!(room.call("git_sync_stop", json!({})), Ok(json!(false)));
    let now = room.look()["running"].clone();
    let pull = json!({ "host": "forgejo", "doing": "pull", "can_stop": false });
    assert_eq!(now, pull);
    // The page is told, so that it takes Stop away.
    let told = |event: Value| event["doing"] == "pull" && event["can_stop"] == false;
    assert!(room.events.try_iter().any(told));
    room.flag("go");
    let pulled = pulling.join().unwrap().unwrap();
    assert_eq!(pulled["moved"]["commits"], 1);
}

#[test]
fn closing_rook_waits_for_a_pull_that_replaces_files() {
    let room = Room::behind_a_slow_filter("exchange-close-pull");
    let pulling = room.press_until("git_sync_pull", "started");
    let exchange = Arc::clone(&room.app.state::<Arc<Exchange>>());
    std::thread::scope(|scope| {
        let closing = scope.spawn(|| exchange.shut());
        while !exchange.now().is_closing {
            std::thread::sleep(Duration::from_millis(5));
        }
        room.flag("go");
        closing.join().unwrap();
    });
    let pulled = pulling.join().unwrap().unwrap();
    assert_eq!(pulled["moved"]["commits"], 1);
    assert!(room.repo.join("z.slow").exists());
    assert_eq!(room.locks(), Vec::<PathBuf>::new());
}

#[test]
fn a_pull_that_changed_files_refuse_says_what_a_commit_leads_to() {
    let room = Room::on_topic("exchange-refused-pull");
    fs::write(room.repo.join("f"), "mine\n").unwrap();
    room.someone_pushes("f", "topic");
    let refused = room.press("git_sync_pull").unwrap_err();
    assert_eq!(refused["kind"], "local_changes");
    let message = refused["message"].as_str().unwrap();
    assert!(message.contains("The pull can wait"), "{message}");
    assert!(message.contains("have to be merged"), "{message}");
}

/// Stopped in the middle, a switch can leave files half changed.
#[test]
fn a_switch_is_not_stopped() {
    let exchange = exchange_alone();
    let switching = exchange.begin("a", Task::ChangeBranches).unwrap();
    assert!(!exchange.stop("a", false));
    assert!(!switching.cancel.is_cancelled());
    drop(switching);
    let asking = exchange.begin("a", Task::AskAboutBranch).unwrap();
    assert!(!exchange.stop("b", false));
    assert!(!exchange.stop("a", true));
    assert!(exchange.stop("a", false));
    assert!(asking.cancel.is_cancelled());
}

#[test]
fn a_stop_before_a_pull_replaces_files_ends_it_there() {
    let exchange = exchange_alone();
    let pull = Task::Exchange(Side::Forgejo, Doing::Pull);
    let pulling = exchange.begin("a", pull).unwrap();
    assert!(exchange.stop("a", true));
    assert_eq!(pulling.begin_files(), Err(GitError::Cancelled));
}

/// Presses the window's close button after each of these seconds while a push
/// hangs, and gives what each press led to. If Rook is still open after the
/// last one, the owner says yes. Either way the push must be stopped.
fn close_during_a_push(name: &str, does_page_answer: bool, waits: [u64; 3]) -> Vec<&'static str> {
    let room = Room::on_topic(name);
    room.commit("a");
    let pushing = room.hang_in("git_sync_push");
    let exchange = Arc::clone(&room.app.state::<Arc<Exchange>>());
    let Room {
        window,
        app,
        repo,
        clock,
        ..
    } = room;
    let (tell, told) = mpsc::channel();
    let asks = tell.clone();
    // The name the page listens for, as docs/rook-git.md has it.
    app.listen_any("rook://git-closing", move |_| asks.send("asks").unwrap());
    let (ready, is_ready) = mpsc::channel();
    let owner = std::thread::spawn(move || {
        is_ready.recv().unwrap();
        let mut seen = Vec::new();
        for seconds in waits {
            *clock.lock().unwrap() += Duration::from_secs(seconds);
            window.close().unwrap();
            seen.push(told.recv_timeout(Duration::from_secs(20)).unwrap());
            if seen.ends_with(&["closes"]) {
                return seen;
            }
            if does_page_answer {
                let is_pushing = call(&window, "git_is_pushing", json!({}));
                assert_eq!(is_pushing, Ok(json!(true)));
            }
        }
        call(&window, "git_close_rook", json!({})).unwrap();
        seen
    });
    app.run_return(move |_, event| match event {
        RunEvent::Ready => ready.send(()).unwrap(),
        // Nobody waits for it after a yes.
        RunEvent::Exit => drop(tell.send("closes")),
        _ => {}
    });
    assert!(message_of(pushing.join().unwrap()).contains("may have taken it"));
    assert!(exchange.now().works.is_empty());
    assert_eq!(locks_in(&repo), Vec::<PathBuf>::new());
    owner.join().unwrap()
}

/// Each time, also after the question was answered with "keep it open".
#[test]
fn closing_during_a_push_waits_for_the_owners_answer() {
    let seen = close_during_a_push("exchange-closing", true, [0, 2, 3600]);
    assert_eq!(seen, ["asks", "asks", "asks"]);
}

/// The two seconds count from the first press, so more presses don't make the
/// owner wait longer.
#[test]
fn a_page_that_does_not_answer_cannot_keep_rook_open_during_a_push() {
    let seen = close_during_a_push("exchange-dead-page", false, [0, 1, 1]);
    assert_eq!(seen, ["asks", "asks", "closes"]);
}

/// Presses the window's close button after each of these seconds with unsaved
/// editor text and no push, and gives what each press led to.
fn close_with_unsaved(
    name: &str,
    count: usize,
    does_page_answer: bool,
    waits: [u64; 3],
) -> Vec<&'static str> {
    let room = Room::new(name);
    let Room {
        window, app, clock, ..
    } = room;
    let (tell, told) = mpsc::channel();
    let asks = tell.clone();
    app.listen_any("rook://git-closing", move |_| asks.send("asks").unwrap());
    let (ready, is_ready) = mpsc::channel();
    let owner = std::thread::spawn(move || {
        is_ready.recv().unwrap();
        call(&window, "editor_unsaved", json!({ "count": count })).unwrap();
        let mut seen = Vec::new();
        for seconds in waits {
            *clock.lock().unwrap() += Duration::from_secs(seconds);
            window.close().unwrap();
            seen.push(told.recv_timeout(Duration::from_secs(20)).unwrap());
            if seen.ends_with(&["closes"]) {
                return seen;
            }
            if does_page_answer {
                let is_pushing = call(&window, "git_is_pushing", json!({}));
                assert_eq!(is_pushing, Ok(json!(false)));
            }
        }
        call(&window, "git_close_rook", json!({})).unwrap();
        seen
    });
    app.run_return(move |_, event| match event {
        RunEvent::Ready => ready.send(()).unwrap(),
        RunEvent::Exit => drop(tell.send("closes")),
        _ => {}
    });
    owner.join().unwrap()
}

#[test]
fn closing_with_unsaved_text_waits_for_the_owners_answer() {
    let seen = close_with_unsaved("exchange-unsaved", 1, true, [0, 2, 3600]);
    assert_eq!(seen, ["asks", "asks", "asks"]);
}

#[test]
fn without_unsaved_text_the_window_closes_at_once() {
    let seen = close_with_unsaved("exchange-unsaved-zero", 0, true, [0, 1, 1]);
    assert_eq!(seen, ["closes"]);
}

#[test]
fn a_dead_page_cannot_keep_rook_open_with_unsaved_text() {
    let seen = close_with_unsaved("exchange-unsaved-dead", 1, false, [0, 1, 1]);
    assert_eq!(seen, ["asks", "asks", "closes"]);
}

#[test]
fn unsaved_text_holds_the_window_again_after_it_was_zero() {
    let room = Room::new("exchange-unsaved-again");
    let Room { window, app, .. } = room;
    let (tell, told) = mpsc::channel();
    let asks = tell.clone();
    app.listen_any("rook://git-closing", move |_| asks.send("asks").unwrap());
    let (ready, is_ready) = mpsc::channel();
    let owner = std::thread::spawn(move || {
        is_ready.recv().unwrap();
        call(&window, "editor_unsaved", json!({ "count": 0 })).unwrap();
        call(&window, "editor_unsaved", json!({ "count": 1 })).unwrap();
        window.close().unwrap();
        assert_eq!(told.recv_timeout(Duration::from_secs(20)).unwrap(), "asks");
        assert_eq!(call(&window, "git_is_pushing", json!({})), Ok(json!(false)));
        call(&window, "editor_unsaved", json!({ "count": 0 })).unwrap();
        call(&window, "editor_unsaved", json!({ "count": 1 })).unwrap();
        window.close().unwrap();
        assert_eq!(told.recv_timeout(Duration::from_secs(20)).unwrap(), "asks");
        call(&window, "git_close_rook", json!({})).unwrap();
    });
    app.run_return(move |_, event| match event {
        RunEvent::Ready => ready.send(()).unwrap(),
        RunEvent::Exit => drop(tell.send("closes")),
        _ => {}
    });
    owner.join().unwrap();
}

#[test]
fn without_a_push_the_window_closes_at_once() {
    let room = Room::on_topic("exchange-closes");
    let fetching = room.hang_in("git_sync_fetch");
    let Room { window, app, .. } = room;
    let (ask, asked) = mpsc::channel();
    app.listen_any("rook://git-closing", move |_| ask.send(()).unwrap());
    app.run_return(move |_, event| {
        if let RunEvent::Ready = event {
            window.close().unwrap();
        }
    });
    assert!(asked.try_recv().is_err());
    assert_eq!(fetching.join().unwrap().unwrap_err()["kind"], "stopped");
}

#[test]
fn the_page_is_told_of_progress_and_of_the_end() {
    let room = Room::on_topic("exchange-events");
    while room.events.try_recv().is_ok() {}
    room.commit("a");
    room.press("git_sync_push").unwrap();
    let mut events = Vec::new();
    loop {
        let event = room.events.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(event["repository"], room.id);
        assert_eq!(event["host"], "forgejo");
        let is_end = event["doing"].is_null();
        events.push(event);
        if is_end {
            break;
        }
    }
    let is_sending = |event: &Value| event["progress"]["part"] == "sending";
    assert!(events.iter().any(is_sending), "{events:?}");
}

/// The watch of the Changes and the History view compares only `git status`.
/// The fetch, the push and the refused switch here don't change that.
#[test]
fn an_open_view_is_told_to_look_again_after_each_action() {
    let room = Room::on_topic("exchange-views");
    room.git(&["branch", "--quiet", "--set-upstream-to=main"]);
    room.commit("a");
    room.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
    let (seen, told) = mpsc::channel();
    room.app.listen_any("rook://git-changes", move |_| {
        let _ = seen.send(());
    });
    room.call("git_changes_open", json!({})).unwrap();
    let is_told_after = |act: &dyn Fn()| {
        // Longer than the watch rests between two looks.
        while told.recv_timeout(Duration::from_secs(5)).is_ok() {}
        act();
        told.recv_timeout(Duration::from_secs(20)).unwrap();
    };
    let history = || room.call("git_history_look", json!({})).unwrap();

    let before = history();
    assert_eq!(before["not_pushed"]["count"], 1);
    is_told_after(&|| room.fetch());
    // `main` is a mark in the list again.
    assert_ne!(history()["number"], before["number"]);
    is_told_after(&|| drop(room.press("git_sync_push").unwrap()));
    assert_eq!(history()["not_pushed"]["count"], 0);

    let switch = |branch: &str| room.on_branch("git_branch_switch", branch, &Value::Null);
    is_told_after(&|| drop(switch("none").unwrap_err()));
    is_told_after(&|| drop(switch("main").unwrap()));
    assert_eq!(history()["branch"]["shown"], "main");
    room.someone_pushes("b", "main");
    is_told_after(&|| drop(room.press("git_sync_pull").unwrap()));
    assert_eq!(history()["commits"][0]["title"], "theirs");
}

#[test]
fn an_offline_server_leaves_the_step_at_fetch() {
    let room = Room::new("exchange-offline");
    room.flag("offline");
    let error = room.call("git_sync_fetch", json!({})).unwrap_err();
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("can't be reached"), "{message}");
    assert_eq!(room.step(), json!({ "kind": "fetch" }));
}

/// Such a copy still has to be converted, so there is nothing to fetch from
/// Forgejo with.
#[test]
fn a_fetch_from_github_works_without_a_forgejo_remote() {
    let room = Room::github_only("exchange-unconverted");
    room.git(&["push", "--quiet", "origin", "main"]);
    room.flag("has-a-copy");
    room.call("git_ask_forgejo", json!({})).unwrap();
    let view = room.call("git_look", json!({})).unwrap();
    assert_eq!(view["repositories"][0]["kind"], "forgejo_first");
    assert_eq!(room.look_at_github()["step"]["kind"], "not_allowed");
}

#[test]
fn githubs_copy_of_a_forgejo_repository_is_only_compared() {
    let room = Room::new("exchange-mirror");
    room.server("hub");
    room.remote("github", HUB, "hub");
    room.git(&["push", "--quiet", "github", "main"]);
    room.commit("a");
    room.commit("b");
    room.git(&["push", "--quiet", "origin", "main"]);
    let github = || json!({ "host": "github" });
    room.call("git_sync_fetch", github()).unwrap();
    let look = room.call("git_sync_look", github()).unwrap();
    assert_eq!(look["step"]["kind"], "not_allowed");
    let promote = &look["promote"];
    let between = json!({ "only_forgejo": 2, "only_github": 0 });
    assert_eq!(promote["between"], between);
    assert_eq!(promote["branch"]["shown"], "main");
    // As the server spells it, and with no name of the server.
    assert_eq!(promote["command"], "~/apps/promote/promote Thing");
    assert_eq!(room.look()["promote"]["between"], between);

    room.unflag("connected");
    let push = room.press_on("git_sync_push", &look, "github");
    push.unwrap_err();
    let pull = room.press_on("git_sync_pull", &look, "github");
    assert_eq!(pull.unwrap_err()["kind"], "refused");
    assert!(!room.connected());
}

#[test]
fn what_waits_for_promote_is_counted_only_after_a_fetch_from_both() {
    let room = Room::new("exchange-promote-both");
    room.server("hub");
    room.remote("github", HUB, "hub");
    room.git(&["push", "--quiet", "github", "main"]);
    // Forgejo only: what Rook knows of GitHub could be old.
    room.fetch();
    let promote = room.look()["promote"].clone();
    assert_eq!(promote["is_fetched"], false);
    assert_eq!(promote["between"], Value::Null);
    // The fetch of GitHub's side gets both.
    let promote = room.look_at_github()["promote"].clone();
    assert_eq!(promote["is_fetched"], true);
    let between = json!({ "only_forgejo": 0, "only_github": 0 });
    assert_eq!(promote["between"], between);
}

#[test]
fn a_remote_with_another_address_has_to_be_fetched_again() {
    let room = Room::new("exchange-address");
    room.server("second");
    room.fetch();
    assert_eq!(room.step(), json!({ "kind": "nothing_to_do" }));
    let place = spot(&room.id, Side::Forgejo);
    let exchange = Arc::clone(&room.app.state::<Arc<Exchange>>());
    // As the first server would have named it.
    let source = exchange.now().fresh[&place].clone();
    let default = (source, "main".to_string());
    exchange.now().defaults.insert(place, default);
    let marked = || {
        let found = room.call("git_branches", json!({})).unwrap();
        let all = found["branches"].as_array().unwrap().clone();
        all.iter().any(|one| one["is_default"] == true)
    };
    assert!(marked());

    let config = room.repo.join(".git/config");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(&config, text.replace("/forge/", "/second/")).unwrap();
    assert_eq!(room.step(), json!({ "kind": "fetch" }));
    assert!(!marked(), "the second server has not named its default");
}

#[test]
fn a_github_only_repository_asks_before_its_first_push() {
    let room = Room::github_only("exchange-github-only");
    let look = room.look_at_github();
    assert_eq!(look["step"], json!({ "kind": "push", "commits": null }));
    assert_eq!(look["asks_first"], true);
    let error = room.press_on("git_sync_push", &look, "github");
    assert_eq!(error.unwrap_err()["kind"], "confirm_github_only");
}

#[test]
fn a_pull_from_github_without_an_answer_from_forgejo_needs_a_yes_each_time() {
    let room = Room::behind_github("exchange-unchecked-pull", true);
    room.flag("down");
    let look = room.look_at_github();
    assert_eq!(look["step"], json!({ "kind": "pull", "commits": 1 }));
    let pull = |look: &Value, token: &Value| room.pull_from_github(look, token);
    let ask = |look: &Value| {
        let asked = room.press_on("git_sync_ask_pull", look, "github");
        asked.unwrap()
    };
    assert_eq!(pull(&look, &Value::Null).unwrap_err()["kind"], "ask_again");
    let asked = ask(&look);
    let description = asked["description"].as_str().unwrap();
    // No reason, as it is only about reaching Forgejo.
    let start = "Forgejo gave no answer. Rook therefore can't check";
    assert!(description.starts_with(start), "{description}");
    assert!(description.contains("sends nothing"), "{description}");

    // The yes is for `main` only.
    room.git(&["switch", "--quiet", "--create", "other"]);
    let other = room.look_at_github();
    let refused = pull(&other, &asked["token"]).unwrap_err();
    assert_eq!(refused["kind"], "ask_again");
    room.git(&["switch", "--quiet", "main"]);
    assert!(!room.repo.join("a").exists());

    let yes = ask(&look);
    // Nobody can be asked about what is not here any more.
    let stale = room.press_on("git_sync_ask_pull", &other, "github");
    assert!(message_of(stale).contains("not the one"));
    let pulled = pull(&look, &yes["token"]).unwrap();
    assert_eq!(pulled["moved"]["commits"], 1);
    let now = room.look_at_github();
    let again = pull(&now, &yes["token"]).unwrap_err();
    assert_eq!(again["kind"], "ask_again");

    // Forgejo answers: no question if it has none, and no pull if it has one.
    room.unflag("down");
    assert_eq!(pull(&now, &Value::Null), Ok(json!("nothing_new")));
    room.flag("has-a-copy");
    assert_eq!(pull(&now, &Value::Null).unwrap_err()["kind"], "refused");
}

#[test]
fn the_question_before_an_unchecked_pull_says_why_forgejo_gave_no_answer() {
    let room = Room::behind_github("exchange-unchecked-why", true);
    room.flag("signed-out");
    let look = room.look_at_github();
    let refused = room.pull_from_github(&look, &Value::Null).unwrap_err();
    assert_eq!(refused["kind"], "ask_again");
    let asked = room.press_on("git_sync_ask_pull", &look, "github").unwrap();
    let description = asked["description"].as_str().unwrap();
    let start =
        "Forgejo gave no answer: Forgejo refused the sign-in of `forgejo-api` (HTTP 401). Rook";
    assert!(description.starts_with(start), "{description}");
}

/// Rook doesn't know that this repository is only on GitHub.
#[test]
fn without_the_github_only_answer_no_pull_happens_while_forgejo_gives_none() {
    let room = Room::behind_github("exchange-unconfirmed-pull", false);
    room.flag("down");
    let look = room.look_at_github();
    assert_eq!(look["step"], json!({ "kind": "pull", "commits": 1 }));
    // A yes changes nothing about it.
    let asked = room.press_on("git_sync_ask_pull", &look, "github").unwrap();
    for token in [&Value::Null, &asked["token"]] {
        let refused = room.pull_from_github(&look, token).unwrap_err();
        assert_eq!(refused["kind"], "refused");
        let message = refused["message"].as_str().unwrap();
        assert!(
            message.contains("can't check now whether this repository is on Forgejo too"),
            "{message}"
        );
        assert!(
            message.contains("Pull again once Forgejo answers"),
            "{message}"
        );
    }
    assert!(!room.repo.join("a").exists());

    room.unflag("down");
    let pulled = room.pull_from_github(&look, &Value::Null).unwrap();
    assert_eq!(pulled["moved"]["commits"], 1);
}

#[test]
fn branches_are_made_and_switched_and_deleted_after_a_question() {
    let room = Room::new("exchange-branches");
    let make = |name: &str, start: Value| {
        let arguments = json!({ "name": name, "start": start });
        room.call("git_branch_create", arguments)
    };
    let switched = json!({ "switched": { "note": null, "differ": [] } });
    assert_eq!(make("topic", Value::Null), Ok(switched));
    assert_eq!(room.look()["branch"]["shown"], "topic");
    make("a:b", Value::Null).unwrap_err();
    let remote = json!(hex(b"origin/main"));
    make("from-server", remote).unwrap();
    assert_eq!(room.look()["branch"]["shown"], "from-server");
    let expected = ["from-server", "main", "topic", "origin/main"];
    assert_eq!(room.branches(), expected);

    let none = Value::Null;
    room.on_branch("git_branch_switch", "topic", &none).unwrap();
    assert_eq!(room.look()["branch"]["shown"], "topic");
    room.commit("only-here");
    room.on_branch("git_branch_switch", "main", &none).unwrap();

    let ask = || room.on_branch("git_branch_ask_delete", "topic", &none);
    let asked = ask().unwrap();
    assert_eq!(asked["lost"], 1);
    room.git(&["update-ref", "refs/heads/topic", "main"]);
    let changed = room.on_branch("git_branch_delete", "topic", &asked["token"]);
    assert_eq!(changed.unwrap_err()["kind"], "ask_again");
    let asked = ask().unwrap();
    let deleted = room.on_branch("git_branch_delete", "topic", &asked["token"]);
    let bring_back = deleted.unwrap()["bring_back"].to_string();
    assert!(bring_back.contains("topic"), "{bring_back}");
    assert_eq!(room.branches(), ["from-server", "main", "origin/main"]);
}

#[test]
fn a_new_branch_stays_when_the_switch_to_it_is_refused() {
    let room = Room::on_topic("exchange-create-refused");
    room.someone_pushes("f", "topic");
    room.fetch();
    fs::write(room.repo.join("f"), "mine\n").unwrap();
    let start = json!(hex(b"origin/topic"));
    let arguments = json!({ "name": "new", "start": start });
    let made = room.call("git_branch_create", arguments).unwrap();
    assert_eq!(made["not_switched"]["kind"], "local_changes");
    assert!(room.branches().contains(&"new".to_string()));
    assert_eq!(room.look()["branch"]["shown"], "topic");
    let text = fs::read_to_string(room.repo.join("f")).unwrap();
    assert_eq!(text, "mine\n");
}

#[test]
fn a_refused_switch_says_what_is_in_the_way() {
    let room = Room::new("exchange-switch");
    room.git(&["switch", "--quiet", "--create", "topic"]);
    room.commit("new");
    fs::write(room.repo.join("f"), "topic\n").unwrap();
    room.git(&["commit", "--quiet", "--all", "--message=topic"]);
    room.git(&["switch", "--quiet", "main"]);
    let switch = || {
        let done = room.on_branch("git_branch_switch", "topic", &Value::Null);
        let error = done.unwrap_err();
        let message = error["message"].as_str().unwrap().to_string();
        (error["kind"].clone(), message)
    };
    fs::write(room.repo.join("new"), "mine\n").unwrap();
    let (kind, message) = switch();
    assert_eq!(kind, "in_the_way");
    assert!(message.contains("new"), "{message}");
    fs::remove_file(room.repo.join("new")).unwrap();
    fs::write(room.repo.join("f"), "mine\n").unwrap();
    let (kind, message) = switch();
    assert_eq!(kind, "local_changes");
    assert!(message.contains('f'), "{message}");
}

#[test]
fn asking_before_a_deletion_can_be_stopped() {
    let room = Room::new("exchange-stop-ask");
    room.git(&["branch", "topic"]);
    room.flag("hangs");
    let window = room.window.clone();
    let arguments = json!({ "repository": room.id, "branch": hex(b"topic") });
    let asking = std::thread::spawn(move || call(&window, "git_branch_ask_delete", arguments));
    wait_for(&room.s.root.join("waiting"));
    assert_eq!(room.call("git_branch_stop", json!({})), Ok(json!(true)));
    assert_eq!(asking.join().unwrap().unwrap_err()["kind"], "stopped");
    assert!(room.branches().contains(&"topic".to_string()));
}
