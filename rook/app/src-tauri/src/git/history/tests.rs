//! The commands as the page calls them, on a made-up home folder. The server is
//! only an address, and a stand-in `ssh` writes down every connection to it.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::{App, WebviewWindow};

use super::super::hosts;
use super::super::log::tests::many;
use super::super::remember::{self, Store};
use super::super::run::Deadline;
use super::super::screen::{self, id_of};
use super::super::test_repo::{TestRepo, script};
use super::*;
use crate::tests::{call, main_window};

const ORIGIN: &str = "[remote \"origin\"]\n\turl = ssh://git@forge.example.com:2222/o/mine.git\n";

struct Room {
    window: WebviewWindow<MockRuntime>,
    _app: App<MockRuntime>,
    r: TestRepo,
    /// Of `r.repo`, which is in the projects folder.
    id: String,
    /// Is there once something has connected to the server.
    connected: PathBuf,
}

impl Room {
    /// An empty repository with `origin` on Forgejo, which has answered once.
    fn new(name: &str) -> Room {
        let room = Room::unreached(name);
        room.r.config(ORIGIN);
        room.call("git_ask_forgejo", json!({})).unwrap();
        room
    }

    /// Without a remote, and before Forgejo's first answer.
    fn unreached(name: &str) -> Room {
        let mut r = TestRepo::new(name);
        let bin = r.stand_ins();
        let connected = r.root.join("connected");
        script(
            &bin.join("ssh"),
            &format!(
                "case \" $* \" in *' -G '*) echo 'hostname forge.example.com'; exit ;; esac\n\
                 echo > '{}'\nexit 255",
                connected.display()
            ),
        );
        script(
            &bin.join("forgejo-api"),
            r#"case "$2" in
*page=1) echo '{"data":[{"name":"mine","ssh_url":"ssh://git@forge.example.com:2222/o/mine.git"}]}' ;;
*) echo '{"data":[]}' ;;
esac"#,
        );
        let projects = r.root.join("home/Documents/Projects");
        fs::create_dir_all(&projects).unwrap();
        fs::rename(&r.repo, projects.join("mine")).unwrap();
        r.repo = projects.join("mine").canonicalize().unwrap();

        let (root, git) = (r.root.clone(), Arc::clone(&r.git));
        let desk = Desk::new(move || Ok(screen::tests::tools(&root, &git)));
        let app = mock_builder()
            .plugin(screen::plugin_with(desk))
            .plugin(plugin())
            .invoke_handler(tauri::generate_handler![
                crate::git::screen::git_ask_forgejo,
                crate::git::history::git_history_look,
                crate::git::history::git_history_page,
                crate::git::history::git_history_commit,
                crate::git::history::git_history_diff,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        Room {
            window: main_window(&app),
            _app: app,
            id: id_of(&r.repo),
            r,
            connected,
        }
    }

    /// Calls `command` for this repository, on Forgejo unless told otherwise.
    fn call(&self, command: &str, mut arguments: Value) -> Result<Value, Value> {
        arguments["repository"] = json!(self.id);
        if arguments["host"].is_null() {
            arguments["host"] = json!("forgejo");
        }
        call(&self.window, command, arguments)
    }

    fn look(&self) -> Value {
        self.call("git_history_look", json!({})).unwrap()
    }

    fn page(&self, look: &Value, after: usize) -> Result<Value, Value> {
        let arguments = json!({ "look": look["number"], "after": after });
        self.call("git_history_page", arguments)
    }

    fn commit(&self, id: &Value) -> Result<Value, Value> {
        self.call("git_history_commit", json!({ "commit": id }))
    }

    fn diff(&self, id: &Value, file: &str) -> Result<Value, Value> {
        let file = hex(file.as_bytes());
        self.call("git_history_diff", json!({ "commit": id, "file": file }))
    }
}

/// A commit with this title that changes the file `name`.
fn commit(r: &TestRepo, name: &str, title: &'static str) {
    r.write(name, title);
    r.git(&["add", "--all"]);
    r.git(&["commit", "--quiet", title]);
}

/// Whether each commit is marked as not pushed, by its title.
fn marked(view: &Value) -> BTreeMap<String, bool> {
    let commits = view["commits"].as_array().unwrap().iter();
    commits
        .map(|commit| {
            let title = commit["title"].as_str().unwrap().to_string();
            (title, commit["not_pushed"].as_bool().unwrap())
        })
        .collect()
}

fn marks<const N: usize>(expected: [(&str, bool); N]) -> BTreeMap<String, bool> {
    expected.map(|(title, is)| (title.to_string(), is)).into()
}

fn message(refused: Result<Value, Value>) -> String {
    refused.unwrap_err()["message"].as_str().unwrap().into()
}

/// With a merge, the commits that are not pushed need not be the newest ones.
#[test]
fn exactly_the_commits_the_server_lacks_are_marked() {
    let room = Room::new("history-marks");
    let r = &room.r;
    commit(r, "f", "--message=old");
    r.git(&["switch", "--quiet", "--create", "side"]);
    commit(r, "side", "--message=side");
    r.git(&["switch", "--quiet", "main"]);
    commit(r, "f", "--message=pushed");
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    r.git(&["merge", "--quiet", "--no-ff", "--message=merge", "side"]);
    // The upstream is not on the server, and does not count.
    r.git(&["branch", "--quiet", "--set-upstream-to=side"]);

    let look = room.look();
    assert_eq!(look["branch"]["shown"], "main");
    assert_eq!(look["more"], false);
    let expected = [
        ("merge", true),
        ("side", true),
        ("pushed", false),
        ("old", false),
    ];
    assert_eq!(marked(&look), marks(expected));
    let against = json!({ "kind": "branches", "has_this": true });
    let count = json!({ "against": against, "count": 2, "more": false });
    assert_eq!(look["not_pushed"], count);

    // Pushed, as far as this copy knows.
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    let after = room.look();
    assert_ne!(after["number"], look["number"]);
    assert_eq!(after["not_pushed"]["count"], 0);
    assert!(!room.connected.exists());
}

/// They came with the merge, but the server's `topic` lacks them.
#[test]
fn commits_merged_from_the_servers_main_are_not_marked() {
    let room = Room::new("history-merged-main");
    let r = &room.r;
    commit(r, "f", "--message=old");
    r.git(&["switch", "--quiet", "--create", "topic"]);
    commit(r, "topic", "--message=topic");
    r.git(&["update-ref", "refs/remotes/origin/topic", "topic"]);
    r.git(&["switch", "--quiet", "main"]);
    commit(r, "f", "--message=from main");
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    r.git(&["switch", "--quiet", "topic"]);
    r.git(&[
        "merge",
        "--quiet",
        "--no-ff",
        "--message=merge",
        "origin/main",
    ]);
    let expected = [
        ("merge", true),
        ("from main", false),
        ("topic", false),
        ("old", false),
    ];
    assert_eq!(marked(&room.look()), marks(expected));
}

#[test]
fn a_branch_the_server_lacks_is_said_and_its_own_commits_are_marked() {
    let room = Room::new("history-new-branch");
    let r = &room.r;
    commit(r, "f", "--message=old");
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    r.git(&["switch", "--quiet", "--create", "topic"]);
    commit(r, "f", "--message=new");
    let expected = marks([("new", true), ("old", false)]);
    let look = room.look();
    assert_eq!(marked(&look), expected);
    assert_eq!(look["not_pushed"]["against"]["has_this"], false);

    r.git(&["switch", "--quiet", "--detach"]);
    let look = room.look();
    assert_eq!(look["branch"], Value::Null);
    assert_eq!(marked(&look), expected);
    assert_eq!(look["not_pushed"]["against"]["has_this"], false);
}

/// Not "everything is pushed", and not "nothing is".
#[test]
fn what_can_not_be_compared_is_said_and_not_marked() {
    let why = |look: &Value| {
        assert_eq!(marked(look), marks([("old", false)]));
        assert_eq!(look["not_pushed"]["against"]["kind"], "nothing");
        let why = look["not_pushed"]["against"]["why"].as_str();
        why.unwrap().to_string()
    };
    let room = Room::new("history-unknown");
    commit(&room.r, "f", "--message=old");
    let never_seen = why(&room.look());
    assert!(
        never_seen.contains("has not seen any branch"),
        "{never_seen}"
    );
    let github = json!({ "host": "github" });
    let github = room.call("git_history_look", github).unwrap();
    assert_eq!(why(&github), "This copy has no GitHub remote.");
    // Rook may not push there, so it doesn't suggest it.
    room.r
        .config("[remote \"github\"]\n\turl = https://github.com/o/mine.git\n");
    let github = json!({ "host": "github" });
    let never_seen = why(&room.call("git_history_look", github).unwrap());
    assert!(never_seen.contains("first fetch"), "{never_seen}");
    assert!(!never_seen.contains("push"), "{never_seen}");

    let room = Room::unreached("history-unreached");
    commit(&room.r, "f", "--message=old");
    let unreached = why(&room.look());
    assert!(unreached.contains("not reached Forgejo yet"), "{unreached}");
}

/// The branches this copy knows may be those of the server before.
#[test]
fn after_a_changed_address_nothing_is_marked() {
    let room = Room::unreached("history-moved");
    let r = &room.r;
    commit(r, "f", "--message=old");
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    commit(r, "f", "--message=new");
    r.config(ORIGIN);
    let within = Deadline::new(Duration::from_secs(30), None);
    let remotes = hosts::remotes(&r.git, &r.repo, &within).unwrap();
    let store = Store::open(remember::path(&r.root.join("data")));
    store.remember_fetch(&r.repo, &remotes[0], 1).unwrap();
    let config = r.repo.join(".git/config");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(config, text.replace("/o/mine", "/o/moved")).unwrap();

    room.call("git_ask_forgejo", json!({})).unwrap();
    let look = room.look();
    assert_eq!(marked(&look), marks([("new", false), ("old", false)]));
    let why = look["not_pushed"]["against"]["why"].as_str().unwrap();
    assert!(why.contains("another address"), "{why}");
}

/// The page can still show a commit that its list no longer has.
#[test]
fn an_opened_commit_says_itself_whether_it_is_pushed() {
    let room = Room::new("history-commit-mark");
    let r = &room.r;
    commit(r, "f", "--message=old");
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    commit(r, "f", "--message=new");
    let look = room.look();
    let mark = |at: usize| room.commit(&look["commits"][at]["id"]).unwrap()["not_pushed"].clone();
    assert_eq!((mark(0), mark(1)), (json!(true), json!(false)));
    // The same commit again, after a push.
    r.git(&["update-ref", "refs/remotes/origin/main", "main"]);
    room.look();
    assert_eq!(mark(0), json!(false));
}

#[test]
fn a_long_history_comes_in_pages_that_fit_together() {
    let room = Room::new("history-pages");
    many(&room.r, 250);
    room.r
        .git(&["update-ref", "refs/remotes/origin/main", "main~150"]);
    let first = room.look();
    assert_eq!(first["commits"].as_array().unwrap().len(), PAGE);
    assert_eq!(first["commits"][0]["title"], "number 249");
    assert_eq!(first["more"], true);
    assert_eq!(first["not_pushed"]["count"], 150);
    // The same again keeps its number, so the page need not start over.
    assert_eq!(room.look()["number"], first["number"]);

    let second = room.page(&first, 100).unwrap();
    assert_eq!(second["commits"][0]["title"], "number 149");
    assert_eq!(second["commits"][49]["not_pushed"], true);
    assert_eq!(second["commits"][50]["not_pushed"], false);
    let last = room.page(&first, 200).unwrap();
    assert_eq!(last["commits"].as_array().unwrap().len(), 50);
    assert_eq!(last["more"], false);
    // Asking for a page again is fine; skipping what was not shown is not.
    assert_eq!(room.page(&first, 100).unwrap(), second);
    assert!(message(room.page(&first, 251)).contains("has changed"));

    // Another host's history is a look of its own.
    let github = json!({ "host": "github" });
    room.call("git_history_look", github).unwrap();
    room.page(&first, 100).unwrap();

    room.r
        .git(&["commit", "--quiet", "--allow-empty", "--message=late"]);
    let new = room.look();
    assert_eq!(new["commits"][0]["title"], "late");
    assert!(message(room.page(&first, 100)).contains("has changed"));
    // The new look has only its first page so far.
    assert!(message(room.page(&new, 200)).contains("has changed"));
    // A commit from an earlier page can still be opened.
    room.commit(&last["commits"][0]["id"]).unwrap();
}

#[test]
fn a_merge_lists_what_it_brought_in_and_only_shown_things_open() {
    let room = Room::new("history-commit");
    let r = &room.r;
    commit(r, "f", "--message=old");
    r.git(&["switch", "--quiet", "--create", "side"]);
    commit(r, "side", "--message=side");
    r.git(&["switch", "--quiet", "main"]);
    commit(r, "f", "--message=new");
    let merge = "--message=merge\n\nWhy it was merged.";
    r.git(&["merge", "--quiet", "--no-ff", merge, "side"]);
    r.git(&["switch", "--quiet", "--create", "hidden"]);
    commit(r, "f", "--message=hidden");
    let hidden = json!(r.reader().head().unwrap().unwrap());
    r.git(&["switch", "--quiet", "main"]);

    let before = r.git_folder();
    let look = room.look();
    let id = &look["commits"][0]["id"];
    let merge = room.commit(id).unwrap();
    assert_eq!(merge["message"], "merge\n\nWhy it was merged.");
    assert_eq!(merge["entry"]["parents"].as_array().unwrap().len(), 2);
    assert_eq!(merge["files"].as_array().unwrap().len(), 1);
    assert_eq!(merge["files"][0]["path"]["shown"], "side");
    let diff = room.diff(id, "side").unwrap();
    assert_eq!(diff["content"]["kind"], "text");
    let line = &diff["content"]["hunks"][0]["lines"][0];
    assert_eq!(
        (&line["kind"], &line["old"]),
        (&json!("added"), &Value::Null)
    );
    // Nothing to stage from.
    assert_eq!(diff["area"], Value::Null);
    assert_eq!(diff["fingerprint"], Value::Null);

    // Another commit opened in between takes nothing away.
    room.commit(&look["commits"][1]["id"]).unwrap();
    assert_eq!(room.diff(id, "side").unwrap(), diff);

    for refused in [
        room.commit(&hidden),
        room.commit(&json!("HEAD")),
        room.commit(&json!("--all")),
        room.diff(&hidden, "f"),
        room.diff(id, "f"),
    ] {
        assert!(message(refused).contains("has not shown this"));
    }
    // It only reads.
    assert_eq!(r.git_folder(), before);
}

#[test]
fn a_repository_without_commits_has_an_empty_history() {
    let room = Room::new("history-none");
    let look = room.look();
    assert_eq!(look["branch"]["shown"], "main");
    assert_eq!(look["commits"], json!([]));
    assert_eq!(look["not_pushed"], Value::Null);
    commit(&room.r, "f", "--message=first");
    assert_eq!(room.look()["commits"][0]["title"], "first");
}

/// A page can't point a command at any folder it likes.
#[test]
fn only_a_listed_repository_is_taken() {
    let room = Room::new("history-outside");
    let outside = room.r.root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    room.r.try_git_in(&outside, &["init", "--quiet"]).unwrap();
    // Each command passes over what it does not take.
    let arguments = json!({
        "repository": id_of(&outside.canonicalize().unwrap()), "host": "forgejo",
        "look": 1, "after": 0, "commit": "x", "file": "66",
    });
    for command in [
        "git_history_look",
        "git_history_page",
        "git_history_commit",
        "git_history_diff",
    ] {
        let error = call(&room.window, command, arguments.clone()).unwrap_err();
        assert_eq!(error["kind"], "no_repository", "{command}");
    }
}
