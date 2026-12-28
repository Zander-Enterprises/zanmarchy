//! The commands as the page calls them, on a made-up home folder.

use std::fs;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::{App, Listener, WebviewWindow};

use super::super::screen::{self, id_of};
use super::super::test_repo::{TestRepo, script, wait_for};
use super::super::works::CLOSE_LIMIT;
use super::*;
use crate::tests::{call, main_window};

const SOON: Duration = Duration::from_secs(30);
/// Longer than the watch rests between two looks at a small repository.
const QUIET: Duration = Duration::from_secs(5);

pub(crate) struct Room {
    window: WebviewWindow<MockRuntime>,
    app: App<MockRuntime>,
    events: Receiver<Value>,
    pub(crate) r: TestRepo,
    /// Of `r.repo`, which is in the projects folder.
    id: String,
}

impl Room {
    pub(crate) fn new(name: &str) -> Room {
        let mut r = TestRepo::new(name);
        r.stand_ins();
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
                crate::git::changes::git_changes_open,
                crate::git::changes::git_changes_close,
                crate::git::changes::git_changes_refresh,
                crate::git::changes::git_changes_look,
                crate::git::changes::git_changes_file,
                crate::git::changes::git_changes_stage,
                crate::git::changes::git_changes_stage_all,
                crate::git::changes::git_changes_unstage_all,
                crate::git::changes::git_changes_discard_ask,
                crate::git::changes::git_changes_discard,
                crate::git::changes::git_stash_list,
                crate::git::changes::git_changes_leftovers,
                crate::git::changes::git_stash_contents,
                crate::git::changes::git_stash_file,
                crate::git::changes::git_stash_put_aside,
                crate::git::changes::git_stash_restore,
                crate::git::changes::git_stash_ask_delete,
                crate::git::changes::git_stash_delete,
                crate::git::changes::git_commit,
                crate::git::changes::git_commit_stop,
                crate::git::changes::git_amend_ask,
                crate::git::changes::git_amend,
                crate::git::changes::git_undo_ask,
                crate::git::changes::git_undo,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let (seen, events) = mpsc::channel();
        // The name the page listens for, as docs/rook-git.md has it.
        app.listen_any("rook://git-changes", move |event| {
            let _ = seen.send(serde_json::from_str(event.payload()).unwrap());
        });
        Room {
            window: main_window(&app),
            app,
            events,
            id: id_of(&r.repo),
            r,
        }
    }

    /// Calls `command` for this repository.
    pub(crate) fn call(&self, command: &str, mut arguments: Value) -> Result<Value, Value> {
        arguments["repository"] = json!(self.id);
        call(&self.window, command, arguments)
    }

    pub(crate) fn open(&self) -> Value {
        self.call("git_changes_open", json!({})).unwrap()
    }

    fn look(&self) -> Value {
        self.call("git_changes_look", json!({})).unwrap()
    }

    fn file(&self, name: &str) -> Value {
        let id = hex(name.as_bytes());
        self.call("git_changes_file", json!({ "file": id }))
            .unwrap()
    }

    fn stage(&self, file: &Value, area: &str, pick: Value) -> Result<Value, Value> {
        let arguments = json!({ "shown": file["number"], "area": area, "pick": pick });
        self.call("git_changes_stage", arguments)
    }

    fn commit(&self, look: &Value, title: &str) -> Result<Value, Value> {
        let arguments = json!({ "look": look["number"], "title": title, "description": "" });
        self.call("git_commit", arguments)
    }

    /// `file` is the open one, if any.
    fn stage_all(&self, look: &Value, file: &Value) -> Result<Value, Value> {
        let arguments = json!({ "look": look["number"], "shown": file["number"] });
        self.call("git_changes_stage_all", arguments)
    }

    fn staged(&self, name: &'static str) -> String {
        let shown = self.r.reader().read(&Args::new("show").opt(name));
        String::from_utf8(shown.unwrap()).unwrap()
    }

    fn is_told(&self) {
        let event = self.events.recv_timeout(SOON).unwrap();
        assert_eq!(event, json!({ "repository": self.id }));
    }

    /// Waits until the events on their way have come.
    fn until_quiet(&self) {
        while self.events.recv_timeout(QUIET).is_ok() {}
    }
}

/// The page is asked to look again, and nothing was done.
fn assert_stale(done: Result<Value, Value>) {
    let refused = done.unwrap_err();
    let message = refused["message"].as_str().unwrap();
    let is_stale = ["so nothing was done", "so nothing was committed"]
        .iter()
        .any(|words| message.contains(words));
    assert!(is_stale, "{message}");
}

fn hook(r: &TestRepo, name: &str, body: &str) {
    script(&r.repo.join(".git/hooks").join(name), body);
}

fn locks(repo: &Path) -> Vec<String> {
    let files = fs::read_dir(repo.join(".git")).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    names
        .filter(|name| name.ends_with(".lock") || name.starts_with("rook-index-"))
        .collect()
}

#[test]
fn a_file_is_staged_by_line_and_hunk_and_unstaged_and_committed() {
    let room = Room::new("changes-all");
    room.r.write("f", "1\n2\n");
    room.r.commit_all();
    room.r.write("f", "1\n2\n3\n4\n");
    room.open();
    let look = room.look();
    assert_eq!(look["status"]["branch"]["shown"], "main");
    assert_eq!(look["on_default_branch"], true);
    assert_eq!(look["to_commit"]["files"], 0);
    assert_eq!(look["to_commit"]["author"]["email"], "test@example.com");
    assert_eq!(look["refused"], Value::Null);

    let file = room.file("f");
    assert_eq!(file["staged"], Value::Null);
    assert_eq!(file["unstaged"]["no_file"], Value::Null);
    assert_eq!(file["unstaged"]["no_lines"], Value::Null);
    let lines = &file["unstaged"]["content"]["hunks"][0]["lines"];
    assert_eq!(lines[2]["text"], "3");
    let pick = json!({ "kind": "lines", "lines": [{ "hunk": 0, "line": 2 }] });
    room.stage(&file, "unstaged", pick).unwrap();
    assert_eq!(room.staged(":f"), "1\n2\n3\n");

    let file = room.file("f");
    let hunk = json!({ "kind": "hunk", "hunk": 0 });
    room.stage(&file, "unstaged", hunk.clone()).unwrap();
    assert_eq!(room.staged(":f"), "1\n2\n3\n4\n");
    let file = room.file("f");
    assert_eq!(file["unstaged"], Value::Null);
    room.stage(&file, "staged", hunk).unwrap();
    assert_eq!(room.staged(":f"), "1\n2\n");
    let file = room.file("f");
    let whole = json!({ "kind": "file" });
    room.stage(&file, "unstaged", whole).unwrap();

    let look = room.look();
    let made = room.commit(&look, "Adds two lines").unwrap();
    assert_eq!(made["changed_by_hook"], false);
    assert_eq!(made["note"], Value::Null);
    assert_eq!(room.staged("HEAD:f"), "1\n2\n3\n4\n");
    assert_eq!(room.file("f"), Value::Null);
}

#[test]
fn what_is_not_as_shown_is_refused() {
    let room = Room::new("changes-stale");
    room.r.write("f", "1\n");
    room.r.commit_all();
    room.r.write("f", "2\n");
    let whole = json!({ "kind": "file" });
    // Nothing is shown before a repository is open.
    assert_stale(room.commit(&json!({ "number": 1 }), "t"));
    room.open();
    let old = room.file("f");
    // Read again without a change, it is still the same one.
    assert_eq!(room.file("f")["number"], old["number"]);
    room.r.write("f", "3\n");
    assert_stale(room.stage(&old, "unstaged", whole.clone()));
    let new = room.file("f");
    assert_ne!(new["number"], old["number"]);
    assert_stale(room.stage(&old, "unstaged", whole.clone()));
    // This side has no change.
    assert_stale(room.stage(&new, "staged", whole.clone()));
    room.stage(&new, "unstaged", whole).unwrap();

    let look = room.look();
    assert_eq!(room.look()["number"], look["number"]);
    // Staged by someone else after the page was drawn.
    room.r.write("other", "1\n");
    room.r.git(&["add", "other"]);
    assert_stale(room.commit(&look, "t"));
    let now = room.look();
    // The page tells by this that the staged content is another.
    assert_ne!(now["to_commit"]["staged"], look["to_commit"]["staged"]);
    assert_stale(room.commit(&look, "t"));
    let refused = room.commit(&now, " ").unwrap_err();
    assert_eq!(refused["message"], "A commit needs a title.");
    room.commit(&now, "t").unwrap();
}

#[test]
fn a_discard_takes_only_what_was_asked_about() {
    let room = Room::new("changes-discard");
    room.r.write("f", "1\n");
    room.r.commit_all();
    room.r.write("f", "1\n2\n3\n");
    room.open();
    let shown = room.file("f");
    let about = |number: &Value| json!({ "target": { "shown": number, "file": hex(b"f"), "area": "unstaged", "pick": { "kind": "file" } } });
    let ask = |number: &Value| room.call("git_changes_discard_ask", about(number)).unwrap();
    let discard = |number: &Value, asked: &Value| {
        let mut arguments = about(number);
        arguments["token"] = asked["token"].clone();
        room.call("git_changes_discard", arguments)
    };
    let text = || fs::read_to_string(room.r.repo.join("f")).unwrap();

    // The open file is read anew while its question is open.
    let asked = ask(&shown["number"]);
    assert_eq!(asked["lines"], 2);
    room.r.write("f", "4\n");
    assert_ne!(room.file("f")["number"], shown["number"]);
    let refused = discard(&shown["number"], &asked).unwrap_err();
    assert_eq!(refused["kind"], "ask_again");
    assert_eq!(text(), "4\n");

    // And one asked about from the list, which changes on the disk only.
    let asked = ask(&Value::Null);
    room.r.write("f", "5\n");
    let refused = discard(&Value::Null, &asked).unwrap_err();
    assert_eq!(refused["kind"], "ask_again");
    assert_eq!(text(), "5\n");

    let asked = ask(&Value::Null);
    let done = discard(&Value::Null, &asked).unwrap();
    assert_eq!(text(), "1\n");
    let copy = done["copies"][0]["copy"]["shown"].as_str().unwrap();
    assert_eq!(fs::read_to_string(copy).unwrap(), "5\n");
}

#[test]
fn changes_are_put_aside_listed_and_deleted_only_after_a_question() {
    let room = Room::new("changes-stash");
    room.r.write("f", "1\n");
    room.r.commit_all();
    room.r.write("f", "2\n");
    room.r.write("new", "n\n");
    room.open();
    let put = room
        .call("git_stash_put_aside", json!({ "name": "wip" }))
        .unwrap();
    let commit = put["stash"]["commit"].clone();
    let list = || room.call("git_stash_list", json!({})).unwrap();
    assert_eq!(list()[0]["title"], "On main: wip");

    let inside = json!({ "commit": commit, "file": hex(b"new") });
    let lines = room.call("git_stash_file", inside).unwrap();
    assert_eq!(lines["content"]["hunks"][0]["lines"][0]["text"], "n");

    let delete = |token: Value| {
        let arguments = json!({ "commit": commit, "token": token });
        room.call("git_stash_delete", arguments)
    };
    assert_eq!(delete(json!("made-up")).unwrap_err()["kind"], "ask_again");
    assert_eq!(list().as_array().unwrap().len(), 1);
    let asked = room
        .call("git_stash_ask_delete", json!({ "commit": commit }))
        .unwrap();
    delete(asked["token"].clone()).unwrap();
    assert_eq!(list(), json!([]));
}

#[test]
fn stage_all_says_what_it_left_out() {
    let room = Room::new("changes-stage-all");
    room.r.write("a", "1\n");
    room.r.write(".rook-discard-0a", "old\n");
    room.open();
    let look = room.look();
    let left_out = room.stage_all(&look, &Value::Null).unwrap();
    assert_eq!(left_out[0]["shown"], ".rook-discard-0a");
    assert_eq!(left_out.as_array().unwrap().len(), 1);
    assert_eq!(room.staged(":a"), "1\n");
}

/// The list alone can't tell: a file that changes once more keeps its row.
#[test]
fn stage_all_refuses_when_the_open_file_is_not_as_shown() {
    let room = Room::new("changes-stage-all-open");
    room.r.write("f", "1\n");
    room.r.write("other", "1\n");
    room.r.commit_all();
    room.r.write("f", "2\n");
    room.r.write("other", "2\n");
    room.open();
    let (look, old) = (room.look(), room.file("f"));
    room.r.write("f", "secret\n");
    assert_stale(room.stage_all(&look, &old));
    assert_eq!([room.staged(":f"), room.staged(":other")], ["1\n", "1\n"]);

    // Shown again, the old number still stands for the old content.
    let new = room.file("f");
    assert_eq!(room.look()["number"], look["number"]);
    assert_stale(room.stage_all(&look, &old));
    room.stage_all(&look, &new).unwrap();
    assert_eq!(
        [room.staged(":f"), room.staged(":other")],
        ["secret\n", "2\n"]
    );

    // The staged side counts too.
    room.r.write("f", "3\n");
    let (look, old) = (room.look(), room.file("f"));
    room.r.git(&["add", "f"]);
    room.r.write("f", "4\n");
    assert_stale(room.stage_all(&look, &old));
    assert_eq!(room.staged(":f"), "3\n");
}

#[test]
fn an_untracked_file_is_staged_by_line() {
    let room = Room::new("changes-untracked");
    room.r.write("new", "1\n2\n3\n");
    room.open();
    let file = room.file("new");
    assert_eq!(file["unstaged"]["content"]["kind"], "raw_text");
    let pick = json!({ "kind": "lines", "lines": [{ "hunk": 0, "line": 1 }] });
    room.stage(&file, "unstaged", pick).unwrap();
    assert_eq!(room.staged(":new"), "2\n");
    let on_disk = fs::read_to_string(room.r.repo.join("new")).unwrap();
    assert_eq!(on_disk, "1\n2\n3\n");
}

#[test]
fn a_look_says_why_nothing_can_be_committed() {
    let room = Room::new("changes-refused");
    room.r.write("f", "1\n");
    room.r.git(&["add", "f"]);
    // An empty name is one that is missing, whatever the owner's config says.
    room.r.config("[user]\n\tname =\n\temail =\n");
    room.open();
    let look = room.look();
    assert_eq!(look["to_commit"], Value::Null);
    let why = look["refused"].as_str().unwrap();
    assert!(why.contains("git config user.name"), "{why}");
    let refused = room.commit(&look, "t").unwrap_err();
    assert_eq!(refused["message"], why);
}

#[test]
fn a_failing_hook_is_shown_with_all_it_said() {
    let room = Room::new("changes-hook");
    room.r.write("f", "1\n");
    room.r.git(&["add", "f"]);
    hook(&room.r, "pre-commit", "echo one >&2\necho two >&2\nexit 1");
    room.open();
    let refused = room.commit(&room.look(), "t").unwrap_err();
    let message = refused["message"].as_str().unwrap();
    assert!(message.ends_with("one\ntwo\n"), "{message}");
    assert_eq!(room.r.reader().head(), Ok(None));
}

#[test]
fn a_running_commit_can_be_stopped() {
    let room = Room::new("changes-stop");
    room.r.write("f", "1\n");
    room.r.git(&["add", "f"]);
    let runs = room.r.root.join("runs");
    let body = format!(": > '{}'\nexec sleep 60", runs.display());
    hook(&room.r, "pre-commit", &body);
    room.open();
    let look = room.look();
    std::thread::scope(|scope| {
        let window = room.window.clone();
        let arguments = json!({
            "repository": room.id, "look": look["number"], "title": "t", "description": ""
        });
        let commit = scope.spawn(move || call(&window, "git_commit", arguments));
        wait_for(&runs);
        let elsewhere = call(
            &room.window,
            "git_commit_stop",
            json!({ "repository": "x" }),
        );
        assert_eq!(elsewhere, Ok(json!(false)));
        assert_eq!(room.call("git_commit_stop", json!({})), Ok(json!(true)));
        let refused = commit.join().unwrap().unwrap_err();
        assert_eq!(refused["kind"], "other");
    });
    assert_eq!(room.call("git_commit_stop", json!({})), Ok(json!(false)));
    assert_eq!(room.r.reader().head(), Ok(None));
    assert_eq!(locks(&room.r.repo), Vec::<String>::new());
}

#[test]
fn closing_rook_stops_a_commit_and_leaves_no_lock() {
    let room = Room::new("changes-exit");
    room.r.write("f", "1\n");
    room.r.git(&["add", "f"]);
    let runs = room.r.root.join("runs");
    let body = format!(": > '{}'\nexec sleep 60", runs.display());
    hook(&room.r, "pre-commit", &body);
    room.open();
    let look = room.look();
    let arguments = json!({
        "repository": room.id, "look": look["number"], "title": "t", "description": ""
    });
    let window = room.window.clone();
    std::thread::spawn(move || call(&window, "git_commit", arguments));
    wait_for(&runs);
    let started = Instant::now();
    room.app.state::<Arc<Changes>>().shut();
    assert!(started.elapsed() < CLOSE_LIMIT);
    assert_eq!(locks(&room.r.repo), Vec::<String>::new());
    assert_eq!(room.r.reader().head(), Ok(None));
}

#[test]
fn the_page_is_told_of_changes_until_it_closes() {
    let room = Room::new("changes-event");
    let first = room.open();
    room.is_told();
    room.r.write("f", "1\n");
    room.is_told();
    // Also after an action, and when the page asks.
    let whole = json!({ "kind": "file" });
    room.stage(&room.file("f"), "unstaged", whole).unwrap();
    room.is_told();

    // Another view has taken over, so the first one ends nothing.
    let second = room.open();
    room.call("git_changes_close", json!({ "view": first }))
        .unwrap();
    room.look();
    room.call("git_changes_close", json!({ "view": second }))
        .unwrap();
    assert_stale(room.call("git_changes_look", json!({})));
    // Closed, so nothing more is told of it.
    room.until_quiet();
    room.r.write("f", "2\n");
    assert!(room.events.recv_timeout(QUIET).is_err());
}

#[test]
fn the_page_is_told_when_it_asks_and_after_a_refusal() {
    let room = Room::new("changes-asked");
    room.r.write("f", "1\n");
    room.open();
    room.look();
    room.until_quiet();
    // Nothing has changed, so only the asking can bring an event.
    room.call("git_changes_refresh", json!({})).unwrap();
    room.is_told();
    room.until_quiet();
    let file = room.file("f");
    let part = json!({ "kind": "hunk", "hunk": 9 });
    room.stage(&file, "unstaged", part).unwrap_err();
    room.is_told();
}

#[test]
fn a_repository_that_was_left_is_not_watched_any_more() {
    let room = Room::new("changes-left");
    room.open();
    let other = room.r.repo.with_file_name("other");
    fs::create_dir(&other).unwrap();
    room.r.try_git_in(&other, &["init", "--quiet"]).unwrap();
    let id = id_of(&other);
    call(
        &room.window,
        "git_changes_open",
        json!({ "repository": id }),
    )
    .unwrap();
    room.until_quiet();
    room.r.write("f", "1\n");
    assert!(room.events.recv_timeout(QUIET).is_err());
    fs::write(other.join("f"), "1\n").unwrap();
    let event = room.events.recv_timeout(SOON).unwrap();
    assert_eq!(event, json!({ "repository": id }));
}

#[test]
fn files_a_stopped_rook_left_are_listed_also_in_ignored_folders() {
    let room = Room::new("changes-leftovers");
    let name = "build\n\u{1b}/.rook-discard-0123456789abcdef";
    room.r.write(".gitignore", "build*\n");
    room.r.write(name, "1\n");
    let ask = || room.call("git_changes_leftovers", json!({})).unwrap();
    let shown = "build\\n\\u{1b}/.rook-discard-0123456789abcdef";
    assert_eq!(
        ask(),
        json!([{ "shown": shown, "id": hex(name.as_bytes()) }])
    );
    // While a change by Rook runs there is no answer, and that is no failure.
    let _held = room.r.git.hold(&room.r.repo).unwrap();
    assert_eq!(ask(), Value::Null);
}

#[test]
fn a_failure_to_look_for_left_files_is_said() {
    let room = Room::new("changes-leftovers-failure");
    room.r.write(".git/index", "broken");
    let refused = room.call("git_changes_leftovers", json!({})).unwrap_err();
    assert!(
        refused["message"].as_str().unwrap().contains("index"),
        "{refused}"
    );
}

/// A page can't point a command at any folder it likes.
#[test]
fn only_a_listed_repository_is_taken() {
    let room = Room::new("changes-outside");
    let outside = room.r.root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    room.r.try_git_in(&outside, &["init", "--quiet"]).unwrap();
    // Each command passes over what it does not take.
    let arguments = json!({
        "repository": id_of(&outside.canonicalize().unwrap()), "file": "66", "shown": 1,
        "look": 1, "area": "staged", "pick": { "kind": "file" }, "title": "t", "description": "",
        "token": "none",
    });
    for command in [
        "git_changes_open",
        "git_changes_look",
        "git_changes_file",
        "git_changes_leftovers",
        "git_changes_stage",
        "git_changes_stage_all",
        "git_commit",
        "git_amend_ask",
        "git_amend",
        "git_undo_ask",
        "git_undo",
    ] {
        let error = call(&room.window, command, arguments.clone()).unwrap_err();
        assert_eq!(error["kind"], "no_repository", "{command}");
    }
}

#[test]
fn the_last_commit_is_amended_and_undone_as_it_was_shown() {
    let room = Room::new("changes-last");
    room.r.write("f", "1\n");
    room.r.commit_all();
    room.r.write("f", "2\n");
    room.r.commit_all();
    room.open();
    let look = room.look();
    assert_eq!(look["last"]["title"], "test");
    assert_eq!(look["last"]["off"], json!(null));
    let number = &look["number"];

    let wanted = json!({ "look": number, "title": "amended", "description": "why" });
    let question = room.call("git_amend_ask", wanted.clone()).unwrap();
    let described = question["description"].as_str().unwrap();
    assert!(described.contains("titled “amended”"), "{described}");
    let mut confirmed = wanted;
    confirmed["token"] = question["token"].clone();
    let done = room.call("git_amend", confirmed.clone()).unwrap();
    assert!(done["commit"].is_string(), "{done}");

    // What was shown is gone with the old commit.
    assert_stale(room.call("git_amend", confirmed));
    let look = room.look();
    assert_eq!(look["last"]["title"], "amended");
    assert_eq!(look["last"]["description"], "why");

    let number = &look["number"];
    let question = room
        .call("git_undo_ask", json!({ "look": number }))
        .unwrap();
    let confirmed = json!({ "look": number, "token": question["token"] });
    room.call("git_undo", confirmed).unwrap();
    assert_eq!(room.staged("HEAD:f"), "1\n");
    assert_eq!(room.staged(":f"), "2\n");
    let look = room.look();
    let off = look["last"]["off"].as_str().unwrap();
    assert!(off.contains("first one"), "{off}");
    assert_eq!(locks(&room.r.repo), Vec::<String>::new());
}

#[test]
fn the_default_branch_is_the_one_noted_at_the_clone() {
    let r = TestRepo::new("changes-default");
    r.write("f", "1\n");
    r.commit_all();
    let is_default = |r: &TestRepo| is_on_default_branch(&r.reader(), &r.status()).unwrap();
    // Nothing is noted: a usual name counts.
    assert!(is_default(&r));
    r.git(&["switch", "--quiet", "--create=trunk"]);
    assert!(!is_default(&r));

    r.git(&["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
    r.git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/trunk",
    ]);
    assert!(is_default(&r));
    r.git(&["switch", "--quiet", "main"]);
    assert!(!is_default(&r));
    r.git(&["switch", "--quiet", "--detach"]);
    assert!(!is_default(&r));
}
