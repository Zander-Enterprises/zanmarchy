//! A chat in a worktree of its own: how one is made, which folders count as
//! one, and what such a chat shares with its project.

use std::sync::Arc;

use super::super::folders::{FolderPick, SessionView, Worktree};
use super::*;
use crate::git::chats::{RepositoryChat, of_repository};
use crate::git::run::{Args, Git};

/// Git with the room's fake home.
pub(super) fn git_of(home: PathBuf) -> Arc<Git> {
    let env = [
        ("HOME", home.clone()),
        ("XDG_CONFIG_HOME", home.join(".config")),
        ("GIT_CONFIG_NOSYSTEM", "1".into()),
    ];
    let env = env.map(|(name, value)| (name.into(), value.into_os_string()));
    Arc::new(Git::with_env("git", env.to_vec()).unwrap())
}

impl Room {
    pub(super) fn run(&self, folder: &Path, args: Args) {
        git_of(self.home()).change(folder, &args).unwrap();
    }

    /// Turns the project "app" into a repository with one commit on `main`.
    pub(super) fn repository(&self) -> PathBuf {
        let config = "[user]\n\tname = Test\n\temail = test@example.com\n";
        self.scratch.file(&self.home().join(".gitconfig"), config);
        let app = self.scratch.project();
        self.scratch.file(&app.join("note.txt"), "a note");
        let init = Args::new("init").opt("--quiet");
        self.run(&app, init.opt("--initial-branch=main"));
        self.run(&app, Args::new("add").opt("--all"));
        let commit = Args::new("commit").opt("--quiet");
        self.run(&app, commit.opt("--message=First"));
        app
    }

    pub(super) fn kept(&self, name: &str) -> PathBuf {
        self.home()
            .join("Documents/Projects/.rook-worktrees/app")
            .join(name)
    }

    pub(super) fn folder_in(&self, id: i64) -> Folder {
        let store = Store::open(&self.db()).unwrap();
        store.session(SessionId(id)).unwrap().unwrap().folder
    }

    fn how_many(&self) -> usize {
        Store::open(&self.db()).unwrap().sessions().unwrap().len()
    }
}

pub(super) fn new_worktree(task: &str) -> FolderPick {
    FolderPick::NewWorktree {
        project: "app".into(),
        task: task.into(),
    }
}

fn that_one(name: &str) -> FolderPick {
    FolderPick::Worktree {
        project: "app".into(),
        name: name.into(),
    }
}

fn one_of(chats: &Chats, id: i64) -> SessionView {
    let mut all = chats.sessions().unwrap().into_iter();
    all.find(|session| session.session == id).unwrap()
}

#[test]
fn the_window_names_a_worktree_as_the_contract_has_it() {
    let pick = |text: &str| serde_json::from_str::<FolderPick>(text).unwrap();
    assert_eq!(
        pick(r#"{"kind":"worktree","project":"app","name":"x"}"#),
        that_one("x")
    );
    assert_eq!(
        pick(r#"{"kind":"new_worktree","project":"app","task":"Fix it"}"#),
        new_worktree("Fix it")
    );
    assert_eq!(
        serde_json::to_value(that_one("x")).unwrap(),
        json!({ "kind": "worktree", "project": "app", "name": "x" })
    );
}

#[test]
fn a_new_worktree_chat_works_in_a_folder_and_branch_of_its_own() {
    let room = Room::new("wtnew");
    let app = room.repository();
    let chats = room.chats();
    let start = chats.worktree_start("app").unwrap();
    assert_eq!(
        serde_json::to_value(start).unwrap(),
        json!({ "branch": "main", "title": "First" })
    );
    // An unused chat in the project stays where it is, and none is taken again.
    let unused = chats.create(&FolderPick::Project { name: "app".into() }, &[]);
    let one = chats.create(&new_worktree("Fix it"), &[]).unwrap();
    let two = chats.create(&new_worktree("Fix it"), &[]).unwrap();
    assert!(one != two && one != unused.unwrap());
    assert_eq!(room.folder_in(one), Folder::Project(room.kept("fix-it")));
    assert_eq!(room.folder_in(two), Folder::Project(room.kept("fix-it-2")));
    assert!(room.kept("fix-it").join("note.txt").exists());
    assert!(app.join("note.txt").exists());

    let view = one_of(&chats, one).folder;
    let worktree = Worktree {
        project: "app".into(),
        name: "fix-it".into(),
    };
    assert_eq!((view.kind, view.missing), ("project", false));
    assert_eq!(view.worktree, Some(worktree));
    assert_eq!(
        serde_json::to_value(view).unwrap()["worktree"],
        json!({ "project": "app", "name": "fix-it" })
    );

    room.stage.plays(complete("yes"));
    let answer = chats.send(one, "go".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert_eq!(
        room.stage.log().starts.last().unwrap(),
        &room.kept("fix-it")
    );
    // The one that is there: its unused chat is taken again.
    assert_eq!(chats.create(&that_one("fix-it-2"), &[]).unwrap(), two);
}

#[test]
fn a_start_that_cant_be_saved_leaves_no_worktree_and_no_branch() {
    let room = Room::new("wtunsaved");
    let app = room.repository();
    let chats = room.chats();
    chats.close();
    let refused = chats.create(&new_worktree("x"), &[]);
    assert_eq!(kind(refused), ErrorKind::Closing);
    assert!(!room.kept("x").exists());
    assert!(!app.join(".git/refs/heads/rook/x").exists());
    assert_eq!(room.how_many(), 0);
}

#[test]
fn a_project_that_cant_have_one_is_refused_in_plain_words() {
    let room = Room::new("wtplain");
    let chats = room.chats();
    let error = chats.worktree_start("app").unwrap_err();
    assert!(error.message.contains("not a Git repository"), "{error:?}");
    let refused = chats.create(&new_worktree("x"), &[]);
    assert_eq!(kind(refused), ErrorKind::Refused);
    for name in ["", "..", ".rook-worktrees", "app/inner"] {
        assert!(chats.worktree_start(name).is_err(), "{name:?}");
    }
    assert_eq!(room.how_many(), 0);
}

#[test]
fn only_a_worktree_of_its_own_project_is_a_worktree() {
    let room = Room::new("wtshape");
    let app = room.repository();
    let chats = room.chats();
    let real = room.kept("real");
    let first = chats.create(&new_worktree("real"), &[]).unwrap();
    let used = |path: PathBuf| {
        let id = room.session_in(path);
        let view = one_of(&chats, id).folder;
        let sent = chats.send(id, "go".into());
        assert!(sent.is_err(), "{view:?}");
        assert!(view.missing, "{view:?}");
    };
    // A plain folder there, and a `.git` file that borrows the real one's.
    room.scratch.dir(&room.kept("plain"));
    used(room.kept("plain"));
    let borrowed = fs::read_to_string(real.join(".git")).unwrap();
    room.scratch
        .file(&room.kept("borrowed").join(".git"), &borrowed);
    used(room.kept("borrowed"));
    // A link to the real one, and one that leads out.
    room.scratch.link(&real, &room.kept("alias"));
    used(room.kept("alias"));
    // Deeper and shallower than the two shapes.
    room.scratch.dir(&real.join("inner"));
    used(real.join("inner"));
    used(real.parent().unwrap().to_path_buf());
    // A repository that is another project's.
    let other = room.home().join("Documents/Projects/other");
    room.scratch.dir(&other);
    let init = Args::new("init").opt("--quiet");
    room.run(&other, init);
    let moved = room
        .home()
        .join("Documents/Projects/.rook-worktrees/other/real");
    room.scratch.dir(moved.parent().unwrap());
    let add = Args::new("worktree").opt("add").opt("--quiet");
    room.run(&app, add.path(&moved));
    used(moved);

    for name in ["..", ".hidden", "a/b", ""] {
        let refused = chats.create(&that_one(name), &[]);
        assert_eq!(kind(refused), ErrorKind::Refused, "{name:?}");
    }
    for name in ["plain", "borrowed", "alias", "nothing"] {
        assert!(chats.create(&that_one(name), &[]).is_err(), "{name}");
    }
    // Its project has gone.
    fs::rename(&app, room.home().join("app-moved")).unwrap();
    let id = chats.sessions().unwrap().into_iter();
    let id = id.map(|session| session.folder);
    assert!(id.into_iter().all(|folder| folder.missing));
    // A link took its place, which leads to the very same repository.
    room.scratch.link(&room.home().join("app-moved"), &app);
    assert!(one_of(&chats, first).folder.missing);
    fs::remove_file(&app).unwrap();
    fs::rename(room.home().join("app-moved"), &app).unwrap();
    assert!(!one_of(&chats, first).folder.missing);
}

#[test]
fn a_worktree_chat_shares_its_projects_notes() {
    let room = Room::new("wtnotes");
    let app = room.repository();
    let chats = room.chats();
    let id = chats.create(&new_worktree("x"), &[]).unwrap();
    room.stage.plays(complete("yes"));
    let answer = chats.send(id, "remember that tabs are wide".into());
    room.end_of(answer.unwrap());
    let notes = Store::open(&room.db()).unwrap().notes().unwrap();
    let projects: Vec<_> = notes.iter().map(|note| note.project.clone()).collect();
    assert_eq!(projects, [Some(app)]);
    // A chat in the other worktree gets it.
    let other = chats.create(&new_worktree("y"), &[]).unwrap();
    room.stage.plays(complete("yes"));
    let answer = chats.send(other, "and now".into()).unwrap();
    room.end_of(answer);
    assert!(
        room.stage
            .log()
            .prompts
            .last()
            .unwrap()
            .2
            .contains("tabs are wide")
    );
}

#[test]
fn a_worktree_chat_is_found_and_labelled_by_project_and_name() {
    let room = Room::new("wtfound");
    room.repository();
    let chats = room.chats();
    let id = chats.create(&new_worktree("x"), &[]).unwrap();
    let real = room.kept("x").canonicalize().unwrap();
    assert_eq!(
        of_repository(&chats, &real).unwrap(),
        RepositoryChat {
            session: Some(id),
            pick: that_one("x"),
        }
    );
    let found = chats.search("app / x").unwrap().found;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].session, id);
}

#[test]
fn a_chat_whose_worktree_has_gone_can_go_to_a_project() {
    let room = Room::new("wtgone");
    let app = room.repository();
    let chats = room.chats();
    let id = chats.create(&new_worktree("x"), &[]).unwrap();
    let kept = room.kept("x");
    fs::rename(&kept, room.home().join("moved")).unwrap();
    let view = one_of(&chats, id).folder;
    assert!(view.missing && view.worktree.is_some(), "{view:?}");
    let project = FolderPick::Project { name: "app".into() };
    chats
        .relink(id, &kept.display().to_string(), &project)
        .unwrap();
    assert_eq!(room.folder_in(id), Folder::Project(app));
}
