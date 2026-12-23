//! The commands of the merge view, as the page calls them, on made-up
//! repositories with a temporary Trash and a stand-in editor.

use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::{App, WebviewWindow};

use super::super::read::hex;
use super::super::screen::{self, id_of};
use super::super::test_repo::{TestRepo, script, wait_for};
use super::*;
use crate::tests::{call, main_window};

/// The repository `mine`: `main` has `f`; `topic` and the current branch `work`
/// changed it in the same line.
struct Room {
    window: WebviewWindow<MockRuntime>,
    _app: App<MockRuntime>,
    id: String,
    s: TestRepo,
}

impl Room {
    fn new(name: &str) -> Room {
        let mut s = TestRepo::new(name);
        let projects = s.root.join("home/Documents/Projects");
        fs::create_dir_all(projects.join("mine")).unwrap();
        s.repo = projects.join("mine").canonicalize().unwrap();
        s.git(&["init", "--quiet"]);
        s.write("f", "one\ntwo\nthree\n");
        s.commit_all();
        s.git(&["switch", "--quiet", "--create", "topic"]);
        s.write("f", "one\ntheirs\nthree\n");
        s.commit_all();
        s.git(&["switch", "--quiet", "--create", "work", "main"]);
        s.write("f", "one\nours\nthree\n");
        s.commit_all();

        let (root, git) = (s.root.clone(), Arc::clone(&s.git));
        let desk = Desk::new(move || Ok(screen::tests::tools(&root, &git)));
        let editor = s.root.join("editor");
        script(&editor, &format!("touch '{}/opened'", s.root.display()));
        let means = Means {
            trash: Ok(Trash::at(s.root.join("Trash"))),
            editor: Ok(Editor::at(editor, s.root.join("home"))),
        };
        let app = mock_builder()
            .plugin(screen::plugin_with(desk))
            .plugin(plugin_with(means))
            .invoke_handler(tauri::generate_handler![
                git_merge_state,
                git_merge_look,
                git_merge_ask,
                git_merge_start,
                git_merge_ask_keep,
                git_merge_keep,
                git_merge_open,
                git_merge_settle,
                git_merge_ask_abort,
                git_merge_abort,
                git_merge_ask_finish,
                git_merge_finish,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        Room {
            window: main_window(&app),
            _app: app,
            id: id_of(&s.repo),
            s,
        }
    }

    fn call(&self, command: &str, mut arguments: Value) -> Result<Value, Value> {
        if arguments["repository"].is_null() {
            arguments["repository"] = json!(self.id);
        }
        call(&self.window, command, arguments)
    }

    /// The message of a call that has to be refused.
    fn refused(&self, command: &str, arguments: Value) -> String {
        let refused = self.call(command, arguments).unwrap_err();
        refused["message"].as_str().unwrap().into()
    }

    fn state(&self) -> Value {
        self.call("git_merge_state", json!({})).unwrap()
    }

    fn look_at(&self, branch: &str) -> Value {
        let arguments = json!({ "branch": hex(branch.as_bytes()), "remote": false });
        self.call("git_merge_look", arguments).unwrap()
    }

    /// Merges `topic`, which stops at the conflict, and returns the two sides.
    fn stopped(&self) -> Value {
        let look = self.look_at("topic");
        let merged = self.call("git_merge_start", json!({ "look": look["number"] }));
        assert_eq!(merged.unwrap()["stopped"]["conflicts"][0]["shown"], "f");
        self.sides()
    }

    fn sides(&self) -> Value {
        let merging = &self.state()["now"]["merging"];
        json!({ "ours": merging["ours"]["commit"], "theirs": merging["theirs"]["commit"] })
    }

    /// The arguments of a step on the file `f` in the merge of `sides`.
    fn on_f(sides: &Value) -> Value {
        json!({ "sides": sides, "file": hex(b"f") })
    }

    fn read(&self) -> String {
        fs::read_to_string(self.s.repo.join("f")).unwrap()
    }

    fn head(&self) -> String {
        self.s.reader().head().unwrap().unwrap()
    }

    fn keep_theirs(&self, sides: &Value) -> Result<Value, Value> {
        let mut arguments = Room::on_f(sides);
        arguments["side"] = json!("theirs");
        let asked = self.call("git_merge_ask_keep", arguments.clone())?;
        arguments["token"] = asked["question"]["token"].clone();
        self.call("git_merge_keep", arguments)
    }

    fn finish(&self, number: &Value) -> Result<Value, Value> {
        let arguments = json!({ "finish": number, "title": "Merge topic", "description": "" });
        self.call("git_merge_finish", arguments)
    }
}

#[test]
fn a_merge_goes_from_the_look_to_the_commit() {
    let room = Room::new("merging-through");
    assert_eq!(room.state()["now"], "nothing");
    let look = room.look_at("topic");
    assert_eq!(look["into"]["shown"], "work");
    assert_eq!(look["from_shown"], "topic");
    assert_eq!(look["outcome"]["conflicts"][0]["shown"], "f");
    assert_eq!(
        (&look["commits"], &look["is_default"]),
        (&json!(1), &json!(false))
    );
    let incoming = &look["incoming"]["commits"];
    assert_eq!(
        (incoming.as_array().unwrap().len(), &incoming[0]["title"]),
        (1, &json!("test"))
    );
    assert_eq!(look["incoming"]["more"], false);
    let none = room.call("git_merge_ask", json!({ "look": look["number"] }));
    assert_eq!(none, Ok(Value::Null));
    // A server's branch, as the sync control offers it.
    room.s
        .git(&["update-ref", "refs/remotes/origin/topic", "topic"]);
    let arguments = json!({ "branch": hex(b"origin/topic"), "remote": true });
    let theirs = room.call("git_merge_look", arguments).unwrap();
    assert_eq!(theirs["from_shown"], "origin/topic");

    let sides = room.stopped();
    let state = room.state();
    let file = &state["now"]["merging"]["files"][0];
    assert_eq!(file["path"]["shown"], "f");
    assert_eq!(
        (&file["in_ours"], &file["in_theirs"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(state["finish"], Value::Null);

    let kept = room.keep_theirs(&sides).unwrap();
    let copy = kept["copies"][0]["copy"]["shown"].as_str().unwrap();
    assert!(fs::read_to_string(copy).unwrap().contains("<<<<<<< HEAD"));
    assert_eq!(room.read(), "one\ntheirs\nthree\n");

    let state = room.state();
    assert_eq!(state["now"]["merging"]["files"], json!([]));
    let done = room.finish(&state["finish"]).unwrap();
    assert_eq!(done["commit"], json!(room.head()));
    assert_eq!(room.state()["now"], "nothing");
}

#[test]
fn a_merge_into_the_default_branch_needs_the_token_of_its_question() {
    let room = Room::new("merging-default");
    room.s.git(&["switch", "--quiet", "main"]);
    let look = room.look_at("topic");
    assert_eq!(look["is_default"], true);
    let before = room.head();

    let arguments = json!({ "look": look["number"] });
    let unasked = room.call("git_merge_start", arguments.clone()).unwrap_err();
    assert_eq!(unasked["kind"], "ask_again");
    assert_eq!(room.head(), before);

    let question = room.call("git_merge_ask", arguments.clone()).unwrap();
    let description = question["description"].as_str().unwrap();
    assert!(description.contains("pull request"), "{description}");
    let mut arguments = arguments;
    arguments["token"] = question["token"].clone();
    let merged = room.call("git_merge_start", arguments).unwrap();
    assert_eq!(merged["done"]["is_forward"], true);
}

#[test]
fn a_look_that_is_no_longer_the_newest_merges_nothing() {
    let room = Room::new("merging-old-look");
    room.s.git(&["branch", "other", "main"]);
    let old = room.look_at("topic");
    room.look_at("other");
    let before = room.head();
    let why = room.refused("git_merge_start", json!({ "look": old["number"] }));
    assert!(why.contains("out of date"), "{why}");

    // Nor after the branch has changed.
    let shown = room.look_at("topic");
    room.s.git(&["switch", "--quiet", "--create", "another"]);
    let why = room.refused("git_merge_start", json!({ "look": shown["number"] }));
    assert!(why.contains("has changed since"), "{why}");
    assert_eq!(
        (room.head(), room.read().as_str()),
        (before, "one\nours\nthree\n")
    );
    assert_eq!(room.state()["now"], "nothing");
}

#[test]
fn what_one_repository_was_shown_is_of_no_use_in_another() {
    let room = Room::new("merging-two");
    // A clone with the same commits, where the shown merge would fit as well.
    let other = room.s.root.join("home/Documents/Projects/other");
    fs::create_dir_all(&other).unwrap();
    room.s
        .try_git_in(&other, &["clone", "--quiet", "../mine", "."])
        .unwrap();
    room.s
        .try_git_in(&other, &["branch", "topic", "origin/topic"])
        .unwrap();
    // Without the remote, `work` is no default branch and no question stops it.
    room.s
        .try_git_in(&other, &["remote", "remove", "origin"])
        .unwrap();
    let look = room.look_at("topic");
    let elsewhere =
        json!({ "repository": id_of(&other.canonicalize().unwrap()), "look": look["number"] });
    let why = room.refused("git_merge_start", elsewhere);
    assert!(why.contains("out of date"), "{why}");
    assert_eq!(room.state()["now"], "nothing");
    assert_eq!(
        fs::read_to_string(other.join("f")).unwrap(),
        "one\nours\nthree\n"
    );
}

#[test]
fn files_in_the_way_are_named_and_nothing_starts() {
    let room = Room::new("merging-in-the-way");
    room.s.git(&["switch", "--quiet", "topic"]);
    room.s.write("notes", "theirs\n");
    room.s.commit_all();
    room.s.git(&["switch", "--quiet", "work"]);
    room.s.write("notes", "mine\n");
    let arguments = json!({ "branch": hex(b"topic"), "remote": false });
    let why = room.refused("git_merge_look", arguments);
    assert!(why.contains("Move or rename these first:\nnotes"), "{why}");
    assert_eq!(
        fs::read_to_string(room.s.repo.join("notes")).unwrap(),
        "mine\n"
    );
    assert_eq!(room.state()["now"], "nothing");
}

/// Every step on the unfinished merge, for the sides it was shown with.
fn every_step(sides: &Value) -> Vec<(&'static str, Value)> {
    let file = Room::on_f(sides);
    let with = |key: &str, value: Value| {
        let mut arguments = file.clone();
        arguments[key] = value;
        arguments
    };
    let mut keep = with("side", json!("theirs"));
    keep["token"] = json!("x");
    vec![
        ("git_merge_ask_keep", with("side", json!("theirs"))),
        ("git_merge_keep", keep),
        ("git_merge_open", file.clone()),
        ("git_merge_settle", file.clone()),
        ("git_merge_ask_abort", json!({ "sides": sides })),
        ("git_merge_abort", json!({ "sides": sides })),
    ]
}

fn assert_all_stale(room: &Room, sides: &Value) {
    let before = (room.head(), room.read(), room.s.status());
    for (command, arguments) in every_step(sides) {
        let why = room.refused(command, arguments);
        assert!(why.contains("out of date"), "{command}: {why}");
    }
    assert_eq!((room.head(), room.read(), room.s.status()), before);
    assert!(!room.s.root.join("opened").exists());
    assert!(!room.s.root.join("Trash").exists());
}

#[test]
fn a_step_for_a_merge_that_ended_in_a_terminal_does_nothing() {
    let room = Room::new("merging-gone");
    let sides = room.stopped();
    room.s.git(&["merge", "--abort"]);
    assert_all_stale(&room, &sides);
}

#[test]
fn a_step_for_one_merge_is_never_done_to_the_next() {
    let room = Room::new("merging-next");
    room.s
        .git(&["switch", "--quiet", "--create", "second", "main"]);
    room.s.write("f", "one\nsecond\nthree\n");
    room.s.commit_all();
    room.s.git(&["switch", "--quiet", "work"]);
    // Rook's own untouched merge, whose abort needs no question.
    let sides = room.stopped();
    room.s.git(&["merge", "--abort"]);
    assert!(room.s.try_git(&["merge", "--quiet", "second"]).is_err());
    assert_all_stale(&room, &sides);
    assert!(room.read().contains("second"));
}

#[test]
fn the_abort_of_a_merge_begun_elsewhere_asks_first_and_copies() {
    let room = Room::new("merging-elsewhere");
    assert!(room.s.try_git(&["merge", "--quiet", "topic"]).is_err());
    assert_eq!(room.state()["now"]["merging"]["by_rook"], false);
    let sides = room.sides();
    let marked = room.read();

    let unasked = room.call("git_merge_abort", json!({ "sides": sides }));
    assert_eq!(unasked.unwrap_err()["kind"], "ask_again");
    assert_eq!(room.read(), marked);

    let question = room
        .call("git_merge_ask_abort", json!({ "sides": sides }))
        .unwrap();
    let arguments = json!({ "sides": sides, "token": question["token"] });
    let aborted = room.call("git_merge_abort", arguments).unwrap();
    let copy = aborted["copies"][0]["copy"]["shown"].as_str().unwrap();
    assert_eq!(fs::read_to_string(copy).unwrap(), marked);
    assert_eq!(room.read(), "one\nours\nthree\n");
    assert_eq!(room.state()["now"], "nothing");
}

#[test]
fn rooks_own_untouched_merge_is_aborted_without_a_question() {
    let room = Room::new("merging-own-abort");
    let sides = room.stopped();
    let none = room.call("git_merge_ask_abort", json!({ "sides": sides }));
    assert_eq!(none, Ok(Value::Null));
    room.call("git_merge_abort", json!({ "sides": sides }))
        .unwrap();
    assert_eq!(room.read(), "one\nours\nthree\n");
    assert_eq!(room.state()["now"], "nothing");
}

#[test]
fn a_file_with_markers_counts_as_settled_only_after_a_yes_to_that_question() {
    let room = Room::new("merging-settle");
    let sides = room.stopped();
    let doubt = room.call("git_merge_settle", Room::on_f(&sides)).unwrap();
    let message = doubt["message"].as_str().unwrap();
    assert!(message.contains("conflict markers"), "{message}");
    assert_eq!(
        room.state()["now"]["merging"]["files"][0]["path"]["shown"],
        "f"
    );

    let mut arguments = Room::on_f(&sides);
    arguments["accepted"] = json!(doubt["number"].as_u64().unwrap() + 100);
    let why = room.refused("git_merge_settle", arguments.clone());
    assert!(why.contains("out of date"), "{why}");

    arguments["accepted"] = doubt["number"].clone();
    assert_eq!(room.call("git_merge_settle", arguments), Ok(Value::Null));
    assert_eq!(room.state()["now"]["merging"]["files"], json!([]));
}

#[test]
fn a_finish_that_no_longer_fits_commits_nothing() {
    let room = Room::new("merging-late-finish");
    let sides = room.stopped();
    room.keep_theirs(&sides).unwrap();
    let shown = room.state()["finish"].clone();
    let before = room.head();

    // Something else was staged since.
    room.s.write("g", "new\n");
    room.s.git(&["add", "g"]);
    let why = room.finish(&shown).unwrap_err()["message"].to_string();
    assert!(why.contains("has changed since"), "{why}");
    assert_eq!(room.head(), before);

    // Finished in a terminal.
    let shown = room.state()["finish"].clone();
    room.s.git(&["commit", "--quiet", "--no-edit"]);
    let after = room.head();
    room.finish(&shown).unwrap_err();
    assert_eq!(room.head(), after);
}

/// A room on `main`, which has changed the same line as `topic`.
fn on_main(name: &str) -> Room {
    let room = Room::new(name);
    room.s.git(&["switch", "--quiet", "main"]);
    room.s.write("f", "one\nmain\nthree\n");
    room.s.commit_all();
    room
}

#[test]
fn a_merge_into_the_default_branch_begun_elsewhere_is_finished_only_after_a_yes() {
    let room = on_main("merging-finish-default");
    assert!(room.s.try_git(&["merge", "--quiet", "topic"]).is_err());
    room.s.write("f", "one\nboth\nthree\n");
    room.s.git(&["add", "f"]);
    let shown = room.state()["finish"].clone();
    let before = room.head();

    let unasked = room.finish(&shown).unwrap_err();
    assert_eq!(unasked["kind"], "ask_again");
    assert_eq!(room.head(), before);
    let ask = |number: &Value| {
        let arguments = json!({ "finish": number });
        room.call("git_merge_ask_finish", arguments).unwrap()
    };
    let question = ask(&shown);
    let description = question["description"].as_str().unwrap();
    let asks = "Finish the merge of topic into main? main is the default branch";
    assert!(description.starts_with(asks), "{description}");

    // A yes holds only for what was staged when it was asked.
    let yes = |number: &Value, token: &Value| {
        let arguments = json!({
            "finish": number, "title": "Merge topic", "description": "", "token": token
        });
        room.call("git_merge_finish", arguments)
    };
    room.s.write("f", "one\nother\nthree\n");
    room.s.git(&["add", "f"]);
    let shown = room.state()["finish"].clone();
    let late = yes(&shown, &question["token"]).unwrap_err();
    assert_eq!(late["kind"], "ask_again");
    assert_eq!(room.head(), before);

    let question = ask(&shown);
    let done = yes(&shown, &question["token"]).unwrap();
    assert_eq!(done["commit"], json!(room.head()));
    assert_ne!(room.head(), before);
}

#[test]
fn the_finish_of_rooks_own_merge_and_of_one_into_another_branch_needs_no_question() {
    let asks_nothing = |room: &Room| {
        room.s.write("f", "one\nboth\nthree\n");
        room.s.git(&["add", "f"]);
        let shown = room.state()["finish"].clone();
        let asked = room.call("git_merge_ask_finish", json!({ "finish": shown }));
        assert_eq!(asked, Ok(Value::Null));
        room.finish(&shown).unwrap();
        assert_eq!(room.state()["now"], "nothing");
    };

    // Rook's own merge into the default branch, whose start asked.
    let room = on_main("merging-finish-own");
    let look = room.look_at("topic");
    let mut arguments = json!({ "look": look["number"] });
    let question = room.call("git_merge_ask", arguments.clone()).unwrap();
    arguments["token"] = question["token"].clone();
    room.call("git_merge_start", arguments).unwrap();
    asks_nothing(&room);

    // Into a branch that is surely not the default one.
    let room = Room::new("merging-finish-work");
    assert!(room.s.try_git(&["merge", "--quiet", "topic"]).is_err());
    asks_nothing(&room);
}

#[test]
fn the_owners_editor_is_started_for_a_file_in_conflict() {
    let room = Room::new("merging-open");
    let sides = room.stopped();
    room.call("git_merge_open", Room::on_f(&sides)).unwrap();
    wait_for(&room.s.root.join("opened"));
}

#[test]
fn one_step_runs_at_a_time_in_a_repository_and_none_while_rook_closes() {
    let means = Means {
        trash: Ok(Trash::at(PathBuf::new())),
        editor: Err(MergeError::NoMerge),
    };
    let looked_again = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&looked_again);
    let merges = Arc::new(Merges::new(means, move |repository: &str| {
        seen.lock().unwrap().push(repository.to_string());
    }));
    let first = merges.begin("a").unwrap();
    assert!(merges.begin("a").is_err());
    let other = merges.begin("b").unwrap();
    drop(first);
    drop(merges.begin("a").unwrap());
    assert_eq!(*looked_again.lock().unwrap(), ["a", "a"]);

    let stopped = other.cancel.clone();
    std::thread::scope(|scope| {
        let closing = scope.spawn(|| merges.shut());
        while !stopped.is_cancelled() {
            std::thread::yield_now();
        }
        assert!(!closing.is_finished());
        drop(other);
    });
    assert!(merges.begin("a").is_err());
}
