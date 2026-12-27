use std::fs;
use std::os::unix::fs::symlink;
use std::thread;

use super::super::read::Reader;
use super::super::run::Args;
use super::super::test_repo::TestRepo;
use super::*;

/// A fake home with the project "app" in it, which has one commit on `main`.
struct Room {
    s: TestRepo,
    home: PathBuf,
    projects: PathBuf,
    app: PathBuf,
}

fn room(name: &str) -> Room {
    let room = unborn(name);
    room.commit("one.txt", "one\n", "First <commit>");
    room
}

fn unborn(name: &str) -> Room {
    let s = TestRepo::new(&format!("worktrees-{name}"));
    let home = s.root.join("home");
    let projects = home.join("Documents/Projects");
    let app = projects.join("app");
    fs::create_dir_all(&app).unwrap();
    s.try_git_in(&app, &["init", "--quiet"]).unwrap();
    Room {
        s,
        home,
        projects,
        app,
    }
}

impl Room {
    fn run(&self, words: &[&'static str]) {
        self.s.try_git_in(&self.app, words).unwrap();
    }

    fn commit(&self, file: &str, text: &str, message: &'static str) {
        let path = self.app.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        self.run(&["add", "--all"]);
        let commit = Args::new("commit")
            .opt("--quiet")
            .opt_value("--message", message);
        self.s.git.change(&self.app, &commit).unwrap();
    }

    fn start(&self) -> Result<Start, String> {
        start(&self.s.git, &self.home, &self.app)
    }

    fn make(&self, task: &str) -> Result<Made, String> {
        make(&self.s.git, &self.home, &self.projects, "app", task)
    }

    fn worktree(&self, name: &str) -> PathBuf {
        self.projects.join(".rook-worktrees/app").join(name)
    }

    /// Every branch of the project.
    fn branches(&self) -> Vec<String> {
        let args = Args::new("for-each-ref").opt("--format=%(refname:short)");
        let out = Reader::new(&self.s.git, &self.app).read(&args).unwrap();
        String::from_utf8(out)
            .unwrap()
            .lines()
            .map(String::from)
            .collect()
    }

    /// Nothing is left of a try: no branch and no folder.
    fn assert_nothing_made(&self) {
        assert_eq!(self.branches(), ["main"]);
        let kept = self.worktree("");
        let left = fs::read_dir(kept).map(|entries| entries.count());
        assert_eq!(left.unwrap_or(0), 0);
    }
}

#[test]
fn a_name_comes_from_the_owners_words() {
    let long = "a".repeat(50);
    let cut = "a".repeat(40);
    let words = format!("{} {}", "b".repeat(30), "c".repeat(30));
    for (task, name) in [
        ("Fix the Bar!", "fix-the-bar"),
        ("  --force ../../x.lock  ", "force-x-lock"),
        ("grüße an 2 Leute", "gr-e-an-2-leute"),
        ("", "task"),
        ("...--..", "task"),
        ("äöü", "task"),
        (long.as_str(), cut.as_str()),
        (words.as_str(), &"b".repeat(30)),
    ] {
        assert_eq!(slug(task), name, "{task:?}");
    }
    let exact = format!("{} {}", "d".repeat(39), "e");
    assert_eq!(slug(&exact), "d".repeat(39));
}

#[test]
fn a_name_is_never_one_of_a_team_jobs() {
    assert_eq!(numbered("fix", 1), "fix");
    assert_eq!(numbered("fix", 2), "fix-2");
    assert_eq!(numbered("job-7", 1), "task-job-7");
    assert_eq!(numbered("job", 1), "job");
    assert_eq!(numbered("job", 2), "task-job-2");
    assert_eq!(numbered("job-7x", 1), "job-7x");
}

#[test]
fn a_worktree_starts_from_the_default_branch_that_is_there() {
    let room = room("start");
    let start = room.start().unwrap();
    assert_eq!(
        (start.branch.as_str(), start.title.as_str()),
        ("main", "First <commit>")
    );
    // What the remote last said counts before `main`.
    room.run(&["switch", "--quiet", "--create", "trunk"]);
    room.commit("two.txt", "two\n", "Second");
    room.run(&["update-ref", "refs/remotes/origin/trunk", "trunk"]);
    room.run(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/trunk",
    ]);
    let start = room.start().unwrap();
    assert_eq!(
        (start.branch.as_str(), start.title.as_str()),
        ("trunk", "Second")
    );
    // Without that local branch, `main` doesn't take its place.
    room.run(&["switch", "--quiet", "main"]);
    room.run(&["branch", "-D", "trunk"]);
    let why = room.start().unwrap_err();
    assert!(why.contains("no local branch trunk"), "{why}");
}

#[test]
fn without_a_noted_default_main_and_then_master_will_do() {
    let room = room("master");
    room.run(&["branch", "--move", "main", "master"]);
    assert_eq!(room.start().unwrap().branch, "master");
    room.run(&["branch", "--move", "master", "work"]);
    let why = room.start().unwrap_err();
    assert!(why.contains("no local branch main or master"), "{why}");
    // A branch in a folder of that name is not it.
    room.run(&["branch", "main/x"]);
    assert!(room.start().is_err());
}

#[test]
fn what_cant_have_a_worktree_is_said_and_nothing_is_made() {
    let unborn = unborn("unborn");
    let why = unborn.make("x").unwrap_err();
    assert!(why.contains("no commit"), "{why}");

    let bare = room("norepo");
    fs::rename(bare.app.join(".git"), bare.s.root.join("kept")).unwrap();
    let why = bare.make("x").unwrap_err();
    assert!(why.contains("not a Git repository"), "{why}");
    assert!(!bare.projects.join(".rook-worktrees").exists());

    let partial = room("partial");
    partial.run(&["config", "extensions.partialclone", "origin"]);
    let why = partial.make("x").unwrap_err();
    assert!(why.contains("only part"), "{why}");
    let promisor = room("promisor");
    promisor.run(&["config", "remote.origin.promisor", "true"]);
    assert!(promisor.make("x").unwrap_err().contains("only part"));
    promisor.assert_nothing_made();

    // Rook runs no Git below a folder with a `:` in its name.
    let colon = room("colon");
    fs::rename(&colon.app, colon.projects.join("a:b")).unwrap();
    let why = make(&colon.s.git, &colon.home, &colon.projects, "a:b", "x").unwrap_err();
    assert!(why.contains("`:`"), "{why}");
    assert!(!colon.projects.join(".rook-worktrees").exists());
}

#[test]
fn a_repository_that_reaches_dotfiles_gets_no_worktree() {
    // The project is what `~/dotfiles` leads to.
    let linked = room("dotfiles");
    symlink(&linked.app, linked.home.join("dotfiles")).unwrap();
    assert!(linked.make("x").unwrap_err().contains("dotfiles"));
    linked.assert_nothing_made();
    // Its history lies in there.
    let shared = room("dotfiles-shared");
    let dotfiles = shared.home.join("dotfiles");
    fs::create_dir_all(&dotfiles).unwrap();
    fs::rename(shared.app.join(".git"), dotfiles.join("git")).unwrap();
    symlink(dotfiles.join("git"), shared.app.join(".git")).unwrap();
    assert!(shared.start().unwrap_err().contains("dotfiles"));
    assert!(shared.make("x").unwrap_err().contains("dotfiles"));
    assert!(!shared.projects.join(".rook-worktrees").exists());
}

#[test]
fn a_new_worktree_has_the_default_branchs_commit_and_nothing_of_the_owners() {
    let room = room("make");
    room.commit(".gitignore", ".env\n", "Ignore");
    room.run(&["switch", "--quiet", "--create", "work"]);
    room.commit("work.txt", "w\n", "Work");
    fs::write(room.app.join("one.txt"), "not committed\n").unwrap();
    fs::write(room.app.join(".env"), "x\n").unwrap();

    let made = room.make("Fix the bar").unwrap();
    assert_eq!(made.name, "fix-the-bar");
    let folder = room.worktree("fix-the-bar");
    let text = |name: &str| fs::read_to_string(folder.join(name));
    assert_eq!(text("one.txt").unwrap(), "one\n");
    assert!(text("work.txt").is_err() && text(".env").is_err());
    let head = Reader::new(&room.s.git, &folder).head().unwrap();
    let main = Args::new("rev-parse").opt("--verify").name("main");
    let reader = Reader::new(&room.s.git, &room.app);
    assert_eq!(
        head.unwrap().as_bytes(),
        reader.read_line(&main).unwrap().as_slice()
    );
    assert_eq!(room.branches(), ["main", "rook/fix-the-bar", "work"]);
    // The owner's checkout is as it was.
    assert_eq!(
        fs::read_to_string(room.app.join("one.txt")).unwrap(),
        "not committed\n"
    );
}

#[test]
fn no_hook_runs_for_a_new_worktree() {
    let room = room("hooks");
    let ran = format!("touch '{}/ran'", room.s.root.display());
    fs::create_dir_all(room.app.join(".git/hooks")).unwrap();
    for hook in ["post-checkout", "reference-transaction"] {
        super::super::test_repo::script(&room.app.join(".git/hooks").join(hook), &ran);
        let set = format!("[hook \"my-{hook}\"]\n\tevent = {hook}\n\tcommand = {ran}\n");
        room.s.global_config(&set);
    }
    let made = room.make("x").unwrap();
    made.undo(&room.s.git).unwrap();
    assert!(!room.s.root.join("ran").exists());
}

#[test]
fn a_name_that_is_taken_gets_a_number() {
    let room = room("taken");
    assert_eq!(room.make("fix").unwrap().name, "fix");
    assert_eq!(room.make("fix").unwrap().name, "fix-2");
    // A branch alone, a folder alone and a branch below the name take it too.
    room.run(&["branch", "rook/fix-3"]);
    fs::create_dir(room.worktree("fix-4")).unwrap();
    room.run(&["branch", "rook/fix-5/x"]);
    fs::write(room.worktree("fix-6"), "").unwrap();
    symlink("nowhere", room.worktree("fix-7")).unwrap();
    assert_eq!(room.make("fix").unwrap().name, "fix-8");
    assert!(room.worktree("fix-4").read_dir().unwrap().next().is_none());
}

#[test]
fn after_99_there_is_no_name_left() {
    let room = room("full");
    let kept = room.worktree("");
    fs::create_dir_all(&kept).unwrap();
    for number in 1..=99 {
        fs::create_dir(kept.join(numbered("fix", number))).unwrap();
    }
    let why = room.make("fix").unwrap_err();
    assert!(why.contains("taken"), "{why}");
    assert_eq!(room.branches(), ["main"]);
}

#[test]
fn a_link_or_a_file_where_the_worktrees_go_is_never_followed() {
    for (name, at) in [("top", ".rook-worktrees"), ("own", ".rook-worktrees/app")] {
        let room = room(&format!("inway-{name}"));
        let elsewhere = room.s.root.join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        let at = room.projects.join(at);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        symlink(&elsewhere, &at).unwrap();
        let why = room.make("x").unwrap_err();
        assert!(why.contains("link or a file"), "{why}");
        assert!(elsewhere.read_dir().unwrap().next().is_none());
        assert_eq!(room.branches(), ["main"]);
        fs::remove_file(&at).unwrap();
        fs::write(&at, "").unwrap();
        assert!(room.make("x").unwrap_err().contains("link or a file"));
        assert_eq!(room.branches(), ["main"]);
    }
}

#[test]
fn two_starts_at_once_with_the_same_words_get_two_names() {
    let room = room("race");
    let mut names = thread::scope(|scope| {
        let starts = [(); 4].map(|()| scope.spawn(|| room.make("same").unwrap().name));
        starts.map(|start| start.join().unwrap())
    });
    names.sort();
    assert_eq!(names, ["same", "same-2", "same-3", "same-4"]);
}

/// A file's content is gone from the history, so the checkout fails half way.
#[test]
fn a_worktree_that_fails_half_way_leaves_nothing() {
    let room = room("halfway");
    let reader = Reader::new(&room.s.git, &room.app);
    let id = Args::new("rev-parse").opt("--verify").name("main^{tree}");
    let tree = String::from_utf8(reader.read_line(&id).unwrap()).unwrap();
    let list = Args::new("ls-tree").name(&tree);
    let entry = String::from_utf8(reader.read_line(&list).unwrap()).unwrap();
    let blob = entry.split_whitespace().nth(2).unwrap();
    let (folder, file) = blob.split_at(2);
    fs::remove_file(room.app.join(".git/objects").join(folder).join(file)).unwrap();
    assert!(room.make("x").is_err());
    room.assert_nothing_made();
}

#[test]
fn a_sparse_project_and_one_with_a_submodule_get_a_whole_worktree() {
    let room = room("sparse");
    room.commit("out/b.txt", "b\n", "Out");
    room.commit("in/a.txt", "a\n", "In");
    let main = Args::new("rev-parse").opt("--verify").name("main");
    let id = Reader::new(&room.s.git, &room.app)
        .read_line(&main)
        .unwrap();
    let entry = format!("160000,{},sub", String::from_utf8(id).unwrap());
    let add = Args::new("update-index")
        .opt("--add")
        .opt("--cacheinfo")
        .name(entry);
    room.s.git.change(&room.app, &add).unwrap();
    room.run(&["commit", "--quiet", "--message=Submodule"]);
    fs::create_dir(room.app.join("sub")).unwrap();
    room.run(&["sparse-checkout", "set", "in"]);
    assert!(!room.app.join("out/b.txt").exists());

    let made = room.make("x").unwrap();
    let folder = room.worktree("x");
    assert!(folder.join("out/b.txt").exists() && folder.join("sub").is_dir());
    made.undo(&room.s.git).unwrap();
    assert!(!folder.exists());
}

#[test]
fn an_undo_removes_only_what_is_untouched() {
    let room = room("undo");
    let made = room.make("x").unwrap();
    made.undo(&room.s.git).unwrap();
    room.assert_nothing_made();

    let made = room.make("x").unwrap();
    let folder = room.worktree("x");
    fs::write(folder.join("new.txt"), "n\n").unwrap();
    assert!(made.undo(&room.s.git).unwrap_err().contains("kept"));
    assert!(folder.join("new.txt").exists());
    assert_eq!(room.branches(), ["main", "rook/x"]);

    room.s.try_git_in(&folder, &["add", "--all"]).unwrap();
    room.s
        .try_git_in(&folder, &["commit", "--quiet", "--message=n"])
        .unwrap();
    assert!(made.undo(&room.s.git).unwrap_err().contains("kept"));
    assert!(folder.join("new.txt").exists());
    assert_eq!(room.branches(), ["main", "rook/x"]);
}
