//! The commands of the clone dialog, as the page calls them. Stand-ins play
//! `forgejo-api`, `gh` and `ssh`, and temporary repositories are the servers,
//! so nothing uses the network.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;

use serde_json::{Value, json};
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::{App, Listener, WebviewWindow};

use super::super::super::screen;
use super::super::super::test_repo::{TestRepo, script, wait_for};
use super::*;
use crate::tests::{call, main_window};

struct Room {
    window: WebviewWindow<MockRuntime>,
    app: App<MockRuntime>,
    events: Receiver<Value>,
    projects: PathBuf,
    s: TestRepo,
}

/// A repository as Forgejo or GitHub lists it, cloned by `ssh` from
/// `user_host:full_name`.
fn listed(user_host: &str, full_name: &str) -> Value {
    let host = user_host.rsplit('@').next().unwrap();
    json!({
        "name": full_name.split('/').next_back().unwrap(),
        "full_name": full_name,
        "description": format!("the repository {full_name}"),
        "private": true,
        "ssh_url": format!("{user_host}:{full_name}.git"),
        "clone_url": format!("https://{host}/{full_name}.git"),
    })
}

fn forgejo(full_name: &str) -> Value {
    listed("git@forge.example.com", full_name)
}

fn github(full_name: &str) -> Value {
    listed("git@github.com", full_name)
}

impl Room {
    fn new(name: &str) -> Room {
        let mut s = TestRepo::new(name);
        let bin = s.stand_ins();
        let root = s.root.display();
        script(
            &bin.join("ssh"),
            &format!(
                r#"for last; do :; done
case " $* " in
*" -G "*ssh.github.com*) echo "hostname ssh.github.com"; exit ;;
*" -G "*github.com*) echo "hostname github.com"; exit ;;
*" -G "*gitlab*) echo "hostname gitlab.example.com"; exit ;;
*" -G "*) echo "hostname forge.example.com"; exit ;;
*git@github.com*) cd '{root}/github' || exit 1 ;;
*) cd '{root}/forgejo' || exit 1 ;;
esac
echo "$*" >> '{root}/connected'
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
                r#"waits=0
while [ -e '{root}/slow' ] && [ $waits -lt 200 ]; do
    touch '{root}/waiting'
    sleep 0.1
    waits=$((waits + 1))
done
[ -e '{root}/forgejo-down' ] && {{ echo "cannot connect" >&2; exit 1; }}
case "$2" in
*page=1) cat '{root}/forgejo.json' ;;
*) if [ -e '{root}/endless' ]; then cat '{root}/forgejo.json'; else echo '{{"data":[]}}'; fi ;;
esac"#
            ),
        );
        script(
            &bin.join("gh"),
            &format!(
                r#"[ -e '{root}/github-down' ] && {{ echo "no sign-in" >&2; exit 4; }}
if [ "$1" = config ]; then cat '{root}/protocol'; exit; fi
case "$6" in
*page=1) cat '{root}/github.json' ;;
*) echo '[]' ;;
esac"#
            ),
        );
        // Should a test ever clone over HTTPS, it must not leave this PC.
        s.global_config(&format!(
            "[url \"{root}/no-network/\"]\n\tinsteadOf = https://\n"
        ));
        let projects = s.root.join("home/Documents/Projects");
        fs::create_dir_all(&projects).unwrap();

        let (root, git) = (s.root.clone(), Arc::clone(&s.git));
        let desk = Desk::new(move || Ok(screen::tests::tools(&root, &git)));
        let app = mock_builder()
            .plugin(screen::plugin_with(desk))
            .plugin(plugin())
            .invoke_handler(tauri::generate_handler![
                git_clone_list,
                git_clone_choose,
                git_clone_start,
                git_clone_stop,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let (seen, events) = mpsc::channel();
        // The name the page listens for, as docs/rook-git.md has it.
        app.listen_any("rook://git-clone", move |event| {
            let _ = seen.send(serde_json::from_str(event.payload()).unwrap());
        });
        let room = Room {
            window: main_window(&app),
            app,
            events,
            projects: projects.canonicalize().unwrap(),
            s,
        };
        room.serves("protocol", "ssh\n");
        room.forgejo_has(&[]);
        room.github_has(&[]);
        room
    }

    fn serves(&self, file: &str, content: &str) {
        fs::write(self.s.root.join(file), content).unwrap();
    }

    /// A server's repository with one commit, and its entry in the host's list.
    fn server(&self, host: &str, full_name: &str) {
        let folder = self.s.root.join(host).join(format!("{full_name}.git"));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("f"), format!("{host}\n")).unwrap();
        for words in [
            &["init", "--quiet"][..],
            &["add", "f"],
            &["commit", "--quiet", "--message=served"],
        ] {
            self.s.try_git_in(&folder, words).unwrap();
        }
    }

    fn forgejo_has(&self, names: &[&str]) {
        fs::create_dir_all(self.s.root.join("forgejo")).unwrap();
        for name in names {
            self.server("forgejo", name);
        }
        let repos: Vec<Value> = names.iter().map(|name| forgejo(name)).collect();
        self.serves("forgejo.json", &json!({ "data": repos }).to_string());
    }

    fn github_has(&self, names: &[&str]) {
        fs::create_dir_all(self.s.root.join("github")).unwrap();
        for name in names {
            self.server("github", name);
        }
        let repos: Vec<Value> = names.iter().map(|name| github(name)).collect();
        self.serves("github.json", &json!(repos).to_string());
    }

    /// A repository on this PC with `origin` at `url`.
    fn local(&self, folder: &str, url: &str) -> PathBuf {
        let path = self.projects.join(folder);
        fs::create_dir_all(&path).unwrap();
        self.s.try_git_in(&path, &["init", "--quiet"]).unwrap();
        let config = path.join(".git/config");
        let mut text = fs::read_to_string(&config).unwrap();
        text.push_str(&format!("[remote \"origin\"]\n\turl = {url}\n"));
        fs::write(config, text).unwrap();
        path
    }

    fn call(&self, command: &str, arguments: Value) -> Result<Value, Value> {
        call(&self.window, command, arguments)
    }

    fn list(&self, host: &str) -> Value {
        let list = self.call("git_clone_list", json!({ "host": host }));
        list.unwrap()
    }

    /// The choice of the repository at `index` of the host's list.
    fn choose(&self, host: &str, index: usize) -> Value {
        let list = self.list(host)["number"].clone();
        let arguments = json!({ "host": host, "list": list, "index": index });
        self.call("git_clone_choose", arguments).unwrap()
    }

    fn start(&self, choice: &Value, host: &str) -> Result<Value, Value> {
        let arguments = json!({ "number": choice["number"], "host": host, "attempt": 1 });
        self.call("git_clone_start", arguments)
    }

    fn origin(&self, folder: &Path) -> String {
        let text = fs::read_to_string(folder.join(".git/config")).unwrap();
        let url = text
            .lines()
            .find_map(|line| line.trim().strip_prefix("url = "));
        url.unwrap().into()
    }

    fn remotes(&self, folder: &Path) -> Vec<u8> {
        self.s.try_git_in(folder, &["remote"]).unwrap().stdout
    }

    fn connected(&self) -> bool {
        self.s.root.join("connected").exists()
    }

    /// Starts a clone that hangs at the server, and waits until it does.
    fn start_hanging(&self, choice: &Value, attempt: u64) -> JoinHandle<Result<Value, Value>> {
        self.serves("hangs", "");
        let window = self.window.clone();
        let arguments =
            json!({ "number": choice["number"], "host": "forgejo", "attempt": attempt });
        let running = std::thread::spawn(move || call(&window, "git_clone_start", arguments));
        wait_for(&self.s.root.join("waiting"));
        running
    }

    fn is_empty(&self) -> bool {
        fs::read_dir(&self.projects).unwrap().count() == 0
    }
}

#[test]
fn a_host_lists_its_repositories_and_marks_those_on_this_pc() {
    let room = Room::new("clone-list");
    room.forgejo_has(&["o/thing", "o/other"]);
    room.github_has(&["o/other"]);
    // Cloned under another name.
    let mine = room.local("mine", "git@forge.example.com:o/Thing.git");
    // The same name as a listed one, but from neither host.
    room.local("other", "git@gitlab.example.com:o/other.git");

    let list = room.list("forgejo");

    let entry = |name: &str, here: Value| {
        let description = json!({ "text": format!("the repository {name}"), "cut": false });
        json!({ "full_name": name, "description": description, "private": true, "here": here })
    };
    let expected = [
        entry("o/thing", json!(id_of(&mine))),
        entry("o/other", json!(null)),
    ];
    assert_eq!(list["repositories"], json!(expected));
    assert_eq!(list["whole"], true);
    assert_eq!(room.list("github")["repositories"][0]["here"], json!(null));
}

#[test]
fn a_host_that_cannot_be_asked_does_not_hide_the_other() {
    let room = Room::new("clone-one-down");
    room.github_has(&["o/thing"]);
    room.serves("forgejo-down", "");

    let forgejo = room.list("forgejo");
    let github = room.list("github");

    let why = forgejo["problem"]["why"].as_str().unwrap();
    assert!(why.contains("Forgejo"), "{why}");
    assert_eq!(github["repositories"][0]["full_name"], "o/thing");

    room.serves("github-down", "");
    fs::remove_file(room.s.root.join("forgejo-down")).unwrap();
    room.forgejo_has(&["o/thing"]);
    assert_eq!(
        room.list("forgejo")["repositories"][0]["full_name"],
        "o/thing"
    );
    assert!(room.list("github")["problem"].is_object());
}

#[test]
fn a_chosen_repository_is_cloned_and_selected_by_its_id() {
    let room = Room::new("clone-forgejo");
    room.forgejo_has(&["o/thing"]);
    let choice = room.choose("forgejo", 0);
    let offer = json!({
        "host": "forgejo",
        "full_name": "o/thing",
        "target": "~/Documents/Projects/thing",
        "here": null,
        "refused": null,
    });
    assert_eq!(choice["offers"], json!([offer]));
    assert!(!room.connected());

    let done = room.start(&choice, "forgejo").unwrap();

    let target = room.projects.join("thing");
    assert_eq!(
        done,
        json!({ "repository": id_of(&target), "has_submodules": false })
    );
    assert_eq!(fs::read_to_string(target.join("f")).unwrap(), "forgejo\n");
    assert_eq!(room.origin(&target), "git@forge.example.com:o/thing.git");
    assert_eq!(room.remotes(&target), b"origin\n");
    assert!(
        room.events
            .try_iter()
            .any(|event| event["part"].is_string())
    );
    // Now it is one of those on this PC.
    let again = room.choose("forgejo", 0);
    assert_eq!(again["offers"][0]["here"], json!(id_of(&target)));
    assert_eq!(again["offers"][0]["refused"], json!(null));
}

#[test]
fn github_alone_is_cloned_with_no_second_remote() {
    let room = Room::new("clone-github");
    room.github_has(&["o/thing"]);
    room.forgejo_has(&["o/else"]);

    let choice = room.choose("github", 0);

    assert_eq!(choice["offers"].as_array().unwrap().len(), 1);
    assert_eq!(choice["unsure"], json!(null));
    room.start(&choice, "github").unwrap();
    let target = room.projects.join("thing");
    assert_eq!(fs::read_to_string(target.join("f")).unwrap(), "github\n");
    assert_eq!(room.origin(&target), "git@github.com:o/thing.git");
    assert_eq!(room.remotes(&target), b"origin\n");
}

#[test]
fn forgejo_is_offered_first_when_it_has_the_github_repository_too() {
    let room = Room::new("clone-twin");
    room.github_has(&["o/thing"]);
    // Another owner and case, as the push rule matches them.
    room.forgejo_has(&["team/Thing"]);

    let choice = room.choose("github", 0);

    let offers = choice["offers"].as_array().unwrap();
    let hosts: Vec<_> = offers.iter().map(|offer| &offer["host"]).collect();
    assert_eq!(hosts, ["forgejo", "github"]);
    assert_eq!(offers[0]["full_name"], "team/Thing");
    room.start(&choice, "forgejo").unwrap();
    let target = room.projects.join("Thing");
    assert_eq!(room.origin(&target), "git@forge.example.com:team/Thing.git");
    // The one on this PC now is Forgejo's, and is shown with it.
    let again = room.choose("github", 0);
    assert_eq!(again["offers"][0]["here"], json!(id_of(&target)));
    assert_eq!(again["offers"][1]["here"], json!(null));
}

#[test]
fn rook_says_when_it_cannot_tell_whether_forgejo_has_it_too() {
    let room = Room::new("clone-unsure");
    room.github_has(&["o/thing"]);
    room.serves("forgejo-down", "");

    let choice = room.choose("github", 0);
    assert_eq!(choice["offers"].as_array().unwrap().len(), 1);
    let why = choice["unsure"].as_str().unwrap();
    assert!(why.contains("Forgejo"), "{why}");

    // A list that does not end may be missing it.
    fs::remove_file(room.s.root.join("forgejo-down")).unwrap();
    room.forgejo_has(&["o/else"]);
    room.serves("endless", "");
    let why = room.choose("github", 0)["unsure"].clone();
    assert_eq!(why, "Forgejo has more repositories than Rook read.");
}

#[test]
fn a_repository_that_cannot_be_cloned_says_why_and_touches_nothing() {
    let room = Room::new("clone-refused");
    room.forgejo_has(&["o/thing"]);
    fs::create_dir(room.projects.join("thing")).unwrap();

    let choice = room.choose("forgejo", 0);

    let refused = choice["offers"][0]["refused"].as_str().unwrap();
    assert!(
        refused.starts_with("~/Documents/Projects/thing is there already"),
        "{refused}"
    );
    let failed = room.start(&choice, "forgejo").unwrap_err();
    assert!(
        failed["message"]
            .as_str()
            .unwrap()
            .contains("there already")
    );
    assert_eq!(
        fs::read_dir(room.projects.join("thing")).unwrap().count(),
        0
    );

    let mut bare = forgejo("o/bare");
    bare["ssh_url"] = json!(null);
    let repos = json!({ "data": [bare, forgejo("o/.git")] });
    room.serves("forgejo.json", &repos.to_string());
    for (index, why) in [
        (0, "gave no SSH address"),
        (1, "won't give a folder the name"),
    ] {
        let choice = room.choose("forgejo", index);
        let refused = choice["offers"][0]["refused"].as_str().unwrap();
        assert!(refused.contains(why), "{refused}");
    }
    assert!(!room.connected());
}

#[test]
fn the_page_can_only_clone_what_it_was_offered() {
    let room = Room::new("clone-stale");
    room.forgejo_has(&["o/thing"]);
    let list = room.list("forgejo")["number"].as_u64().unwrap();
    let choose = |list: u64, index: usize| {
        let arguments = json!({ "host": "forgejo", "list": list, "index": index });
        room.call("git_clone_choose", arguments)
    };
    for refused in [choose(list + 1, 0), choose(list, 1)] {
        let message = refused.unwrap_err()["message"].to_string();
        assert!(message.contains("out of date"), "{message}");
    }
    let choice = choose(list, 0).unwrap();
    let number = choice["number"].as_u64().unwrap();
    for (number, host) in [(number + 1, "forgejo"), (number, "github")] {
        let offer = json!({ "number": number });
        let message = room.start(&offer, host).unwrap_err()["message"].to_string();
        assert!(message.contains("out of date"), "{message}");
    }
    assert!(!room.connected());
    assert!(!room.projects.join("thing").exists());
}

#[test]
fn one_clone_runs_at_a_time_and_stopping_it_leaves_nothing() {
    let room = Room::new("clone-stop");
    room.forgejo_has(&["o/thing"]);
    let choice = room.choose("forgejo", 0);

    let running = room.start_hanging(&choice, 2);
    let second = room.start(&choice, "forgejo").unwrap_err();
    assert!(
        second["message"]
            .as_str()
            .unwrap()
            .contains("still cloning")
    );
    // A stop of another clone leaves this one running.
    room.call("git_clone_stop", json!({ "attempt": 9 }))
        .unwrap();
    let still = room.start(&choice, "forgejo").unwrap_err();
    assert!(still["message"].as_str().unwrap().contains("still cloning"));
    room.call("git_clone_stop", json!({ "attempt": 2 }))
        .unwrap();

    assert_eq!(running.join().unwrap().unwrap_err()["kind"], "stopped");
    assert!(room.is_empty());
}

#[test]
fn a_page_that_loads_again_stops_the_clone_and_leaves_rook_open() {
    let room = Room::new("clone-reload");
    room.forgejo_has(&["o/thing"]);
    let choice = room.choose("forgejo", 0);
    let running = room.start_hanging(&choice, 2);

    page_load(room.app.handle(), PageLoadEvent::Finished);
    {
        let clones = room.app.state::<Arc<Clones>>();
        let now = clones.now();
        let cancel = now.works[0].cancel.as_ref().unwrap();
        assert!(!cancel.is_cancelled());
    }
    page_load(room.app.handle(), PageLoadEvent::Started);

    assert_eq!(running.join().unwrap().unwrap_err()["kind"], "stopped");
    assert!(room.is_empty());
    // The new page can clone what it chooses.
    fs::remove_file(room.s.root.join("hangs")).unwrap();
    let choice = room.choose("forgejo", 0);
    room.start(&choice, "forgejo").unwrap();
}

/// The old page's start may still be on its way when the new page loads.
#[test]
fn a_start_that_arrives_after_a_reload_is_refused() {
    let room = Room::new("clone-late-start");
    room.forgejo_has(&["o/thing"]);
    let choice = room.choose("forgejo", 0);

    page_load(room.app.handle(), PageLoadEvent::Started);
    let refused = room.start(&choice, "forgejo").unwrap_err();

    let message = refused["message"].as_str().unwrap();
    assert!(message.contains("out of date"), "{message}");
    assert!(!room.connected());
    assert!(room.is_empty());
}

#[test]
fn closing_rook_stops_the_clone_and_waits_until_its_folder_is_gone() {
    let room = Room::new("clone-exit");
    room.forgejo_has(&["o/thing"]);
    let choice = room.choose("forgejo", 0);
    let running = room.start_hanging(&choice, 2);
    let projects = room.projects.clone();
    let Room { window, app, .. } = room;
    let clones = Arc::clone(&app.state::<Arc<Clones>>());

    app.run_return(move |_, event| {
        if let RunEvent::Ready = event {
            window.close().unwrap();
        }
    });

    assert_eq!(fs::read_dir(&projects).unwrap().count(), 0);
    assert_eq!(running.join().unwrap().unwrap_err()["kind"], "stopped");
    assert!(clones.begin(3).is_err());
}

#[test]
fn a_github_repository_on_this_pc_is_marked_and_not_cloned_again() {
    let room = Room::new("clone-github-here");
    room.github_has(&["o/thing", "o/other"]);
    // Cloned under other names, one over GitHub's SSH port for networks that
    // block the usual one.
    let mine = room.local("mine", "git@github.com:o/Thing.git");
    let over_443 = room.local("work", "ssh://ssh.github.com:443/o/other.git");

    let list = room.list("github");
    let choice = room.choose("github", 1);

    assert_eq!(list["repositories"][0]["here"], json!(id_of(&mine)));
    assert_eq!(list["repositories"][1]["here"], json!(id_of(&over_443)));
    assert_eq!(choice["offers"][0]["here"], json!(id_of(&over_443)));
    assert_eq!(choice["offers"][0]["refused"], json!(null));
}

#[test]
fn an_answer_that_comes_late_does_not_take_the_place_of_a_newer_one() {
    let room = Room::new("clone-late-choice");
    room.forgejo_has(&["o/thing"]);
    room.github_has(&["o/other"]);
    let number = |host: &str| room.list(host)["number"].clone();
    let (forgejo, github) = (number("forgejo"), number("github"));
    // A GitHub choice asks Forgejo for its list, which now takes its time.
    room.serves("slow", "");
    let window = room.window.clone();
    let arguments = json!({ "host": "github", "list": github, "index": 0 });
    let late = std::thread::spawn(move || call(&window, "git_clone_choose", arguments));
    wait_for(&room.s.root.join("waiting"));
    let arguments = json!({ "host": "forgejo", "list": forgejo, "index": 0 });
    let newer = room.call("git_clone_choose", arguments).unwrap();
    fs::remove_file(room.s.root.join("slow")).unwrap();

    let message = late.join().unwrap().unwrap_err()["message"].to_string();

    assert!(message.contains("out of date"), "{message}");
    room.start(&newer, "forgejo").unwrap();
}

#[test]
fn a_stop_is_said_to_be_one_also_when_the_folder_is_left_or_lost() {
    let why = || Box::new(CloneError::Stopped);
    let folder = || String::from(".rook-clone-0");
    for error in [
        CloneError::Stopped,
        CloneError::Left {
            why: why(),
            folder: folder(),
        },
        CloneError::Lost {
            why: why(),
            folder: folder(),
        },
    ] {
        let said = serde_json::to_value(problem(error)).unwrap();
        assert_eq!(said["kind"], "stopped", "{said}");
    }
}

#[test]
fn a_stop_that_comes_before_the_start_still_counts() {
    let room = Room::new("clone-stop-early");
    room.forgejo_has(&["o/thing"]);
    let choice = room.choose("forgejo", 0);

    room.call("git_clone_stop", json!({ "attempt": 1 }))
        .unwrap();
    let stopped = room.start(&choice, "forgejo").unwrap_err();

    assert_eq!(stopped["kind"], "stopped");
    assert!(!room.connected());
    assert!(!room.projects.join("thing").exists());
}

#[test]
fn github_is_cloned_the_way_gh_is_set_up() {
    let room = Room::new("clone-protocol");
    let tools = screen::tests::tools(&room.s.root, &room.s.git);
    let repo = Repository {
        name: named_repo(&tools, &room),
        description: Text {
            text: String::new(),
            cut: false,
        },
        private: false,
        ssh: Some("git@github.com:o/thing.git".into()),
        https: Some("https://github.com/o/thing.git".into()),
    };
    let url = |side| source(&tools, side, &repo).map(|source| source.url);

    for (protocol, expected) in [
        ("ssh\n", "git@github.com:o/thing.git"),
        ("https\n", "https://github.com/o/thing.git"),
        ("\n", "https://github.com/o/thing.git"),
    ] {
        room.serves("protocol", protocol);
        assert_eq!(url(Side::GitHub), Ok(expected.into()), "{protocol:?}");
        // Forgejo is always cloned over SSH, which `gh` has no say in.
        assert_eq!(url(Side::Forgejo), Ok("git@github.com:o/thing.git".into()));
    }
    room.serves("github-down", "");
    assert!(url(Side::GitHub).is_err());
}

/// A name, which only a host's list can give.
fn named_repo(tools: &Tools, room: &Room) -> RepoName {
    room.github_has(&["o/thing"]);
    let list = ask(tools, Side::GitHub).unwrap();
    list.items[0].name.clone()
}

#[test]
fn the_twin_with_the_same_owner_comes_first() {
    let room = Room::new("clone-twin-owner");
    room.forgejo_has(&["team/thing", "O/Thing"]);
    room.github_has(&["o/thing"]);

    let choice = room.choose("github", 0);

    assert_eq!(choice["offers"][0]["full_name"], "O/Thing");
}
