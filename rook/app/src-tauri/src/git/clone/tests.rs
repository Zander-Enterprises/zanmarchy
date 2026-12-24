//! Clones from a temporary repository into a temporary projects folder. A
//! stand-in `ssh` runs the server's side on this PC, so nothing uses the
//! network.

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::thread;

use super::super::test_repo::{TestRepo, script, wait_for};
use super::*;

const FORGE: &str = "ssh://git@forge.example.com:2222";

struct Test {
    /// Its repository is the server's.
    s: TestRepo,
    home: PathBuf,
    projects: PathBuf,
    from: Source,
}

impl Test {
    fn new(name: &str) -> Test {
        let mut s = TestRepo::new(name);
        let bin = s.stand_ins();
        let root = s.root.display();
        let projects = s.root.join("home/Documents/Projects");
        script(
            &bin.join("ssh"),
            &format!(
                r#"for last; do :; done
case " $* " in
*" -G "*) echo "hostname forge.example.com"; exit ;;
esac
echo "$*" >> '{root}/connected'
if [ -e '{root}/hangs' ]; then
    touch '{root}/waiting'
    sleep 60
fi
if [ -e '{root}/meanwhile' ]; then
    . '{root}/meanwhile'
fi
exec sh -c "$last""#
            ),
        );
        s.write("f", "1\n");
        s.commit_all();
        let from = Source {
            side: Side::Forgejo,
            name: "thing".into(),
            url: format!("{FORGE}{}", s.repo.display()),
        };
        Test {
            home: s.root.join("home"),
            projects,
            s,
            from,
        }
    }

    fn clone_with(&self, git: &Git, cancel: &Cancel) -> Result<Cloned, CloneError> {
        into_projects(git, &self.home, &self.from, cancel, &mut |_| {})
    }

    fn clone_it(&self) -> Result<Cloned, CloneError> {
        self.clone_with(&self.s.git, &Cancel::new())
    }

    /// Runs `shell` in the middle of the clone, when Git has made its folder
    /// and reaches the server.
    fn meanwhile(&self, shell: &str) {
        let projects = self.projects.display();
        let text = format!("cd '{projects}' || exit 1\n{shell}\ncd /\n");
        fs::write(self.s.root.join("meanwhile"), text).unwrap();
    }

    /// Everything in the projects folder, hidden files too.
    fn there(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.projects).unwrap();
        let mut names: Vec<String> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn connections(&self) -> usize {
        let text = fs::read_to_string(self.s.root.join("connected")).unwrap_or_default();
        text.lines().count()
    }
}

#[test]
fn a_clone_gets_its_folder_with_the_server_as_origin() {
    let t = Test::new("clone-origin");
    // The owner's setting would name the remote otherwise.
    t.s.global_config("[clone]\n\tdefaultRemoteName = upstream\n");

    // The projects folder is not there yet, as on a new PC.
    let cloned = t.clone_it().unwrap();

    let target = t.projects.canonicalize().unwrap().join("thing");
    assert_eq!(cloned.path, target);
    assert!(!cloned.has_submodules);
    assert_eq!(t.there(), ["thing"]);
    assert_eq!(fs::read_to_string(target.join("f")).unwrap(), "1\n");
    let remotes = t.s.try_git_in(&target, &["remote"]).unwrap().stdout;
    assert_eq!(remotes, b"origin\n");
    let url = t.s.try_git_in(
        &target,
        &["config", "--get-regexp", "^remote\\.origin\\.url$"],
    );
    let expected = format!("remote.origin.url {}\n", t.from.url);
    assert_eq!(url.unwrap().stdout, expected.as_bytes());
}

#[test]
fn an_existing_target_is_never_written_into() {
    let t = Test::new("clone-existing");
    fs::create_dir_all(&t.projects).unwrap();
    let target = t.projects.join("thing");
    let elsewhere = t.s.root.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let taken = Err(CloneError::Taken("thing".into()));

    // An empty folder, which Git alone would clone into.
    fs::create_dir(&target).unwrap();
    assert_eq!(t.clone_it(), taken);
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);

    fs::write(target.join("mine"), "keep").unwrap();
    assert_eq!(t.clone_it(), taken);
    assert_eq!(fs::read_to_string(target.join("mine")).unwrap(), "keep");
    assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    fs::remove_file(target.join("mine")).unwrap();
    fs::remove_dir(&target).unwrap();

    fs::write(&target, "a file").unwrap();
    assert_eq!(t.clone_it(), taken);
    assert_eq!(fs::read_to_string(&target).unwrap(), "a file");
    fs::remove_file(&target).unwrap();

    for leads_to in [elsewhere.clone(), t.s.root.join("nowhere")] {
        symlink(&leads_to, &target).unwrap();
        assert_eq!(t.clone_it(), taken);
        assert_eq!(fs::read_link(&target).unwrap(), leads_to);
        fs::remove_file(&target).unwrap();
    }
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    assert!(!t.s.root.join("nowhere").exists());
    // Refused before anything was started or made.
    assert_eq!(t.connections(), 0);
    assert!(t.there().is_empty());
}

#[test]
fn a_folder_that_appears_during_the_clone_is_left_alone() {
    let t = Test::new("clone-appears");
    // A plain rename would replace an empty folder.
    t.meanwhile("mkdir thing || exit 1");

    assert_eq!(t.clone_it(), Err(CloneError::Taken("thing".into())));

    assert_eq!(t.there(), ["thing"]);
    assert_eq!(fs::read_dir(t.projects.join("thing")).unwrap().count(), 0);
}

#[test]
fn a_servers_name_cannot_lead_out_of_the_projects_folder() {
    let t = Test::new("clone-names");
    let outside = t.s.root.join("outside").display().to_string();
    for name in [
        "..",
        ".",
        "",
        "a/b",
        "../thing",
        outside.as_str(),
        "a\\b",
        "-x",
        "--upload-pack=x",
        "a\nb",
        "a b",
        "~",
        ".git",
        ".GIT",
    ] {
        let from = Source {
            name: name.into(),
            ..t.from.clone()
        };
        let cloned = into_projects(&t.s.git, &t.home, &from, &Cancel::new(), &mut |_| {});
        assert!(
            matches!(cloned, Err(CloneError::BadName(_))),
            "{name:?}: {cloned:?}"
        );
    }
    assert_eq!(t.connections(), 0);
    assert!(!t.projects.exists());
    assert!(!t.s.root.join("outside").exists());
}

/// Cargo, Node, Claude Code and others look for these above a project.
#[test]
fn a_name_that_tools_read_from_the_folders_above_is_refused() {
    let t = Test::new("clone-above");
    let named = |name: &str| Source {
        name: name.into(),
        ..t.from.clone()
    };
    for name in [
        ".cargo",
        ".claude",
        ".hg",
        ".mise",
        ".mvn",
        ".venv",
        "node_modules",
        "Node_Modules",
    ] {
        let cloned = into_projects(&t.s.git, &t.home, &named(name), &Cancel::new(), &mut |_| {});
        assert_eq!(cloned, Err(CloneError::ReadFromAbove(name.into())));
    }
    assert_eq!(t.connections(), 0);
    assert!(!t.projects.exists());
    let why = CloneError::ReadFromAbove(".cargo".into()).to_string();
    let said = "Some tools would treat it as settings for every project in there.";
    assert!(why.contains(said), "{why}");
    // No address is put in, which could hold a sign-in.
    assert!(
        why.contains("git clone <its address> another-name"),
        "{why}"
    );

    for name in [".github", ".dotfiles", "cargo", "venv", "node_modules2"] {
        assert_eq!(check(&t.home, &named(name)), Ok(()), "{name}");
    }
}

#[test]
fn only_plain_addresses_of_the_host_are_cloned_from() {
    let t = Test::new("clone-addresses");
    let checked = |side, url: &str| {
        let from = Source {
            side,
            name: "thing".into(),
            url: url.into(),
        };
        check(&t.home, &from)
    };
    for (side, url) in [
        (Side::Forgejo, "ssh://git@forge.example.com:2222/o/r.git"),
        (Side::Forgejo, "git@forge.example.com:o/r.git"),
        (Side::GitHub, "git@github.com:o/r.git"),
        (Side::GitHub, "ssh://ssh.github.com:443/o/r.git"),
        (Side::GitHub, "https://github.com/o/r.git"),
    ] {
        assert_eq!(checked(side, url), Ok(()), "{url}");
    }
    for (side, url) in [
        (Side::Forgejo, ""),
        (Side::Forgejo, "ext::sh -c x"),
        (Side::Forgejo, "helper://forge.example.com/o/r"),
        (Side::Forgejo, "-oProxyCommand=x@forge.example.com:o/r"),
        (Side::Forgejo, "ssh://-oProxyCommand=x/o/r"),
        (Side::Forgejo, "git@-forge.example.com:o/r"),
        (Side::Forgejo, "git@forge.example.com:-o/r.git"),
        (
            Side::Forgejo,
            "ssh://git@forge.example.com/o/--upload-pack=x",
        ),
        (
            Side::Forgejo,
            "ssh://git@forge.example.com/o/r with a space",
        ),
        (Side::Forgejo, "/etc"),
        (Side::Forgejo, "file:///etc"),
        (Side::Forgejo, "git://forge.example.com/o/r"),
        // Forgejo is cloned over SSH.
        (Side::Forgejo, "https://forge.example.com/o/r.git"),
        // The other host's.
        (Side::Forgejo, "git@github.com:o/r.git"),
        (Side::GitHub, "git@forge.example.com:o/r.git"),
        (Side::GitHub, "https://forge.example.com/o/r.git"),
        (Side::GitHub, "http://github.com/o/r.git"),
        (Side::GitHub, "https://user:secret!@github.com/o/r.git"),
    ] {
        assert_eq!(checked(side, url), Err(CloneError::BadAddress), "{url}");
    }
}

/// The server's repository holds scripts under the names of Git's hooks.
#[test]
fn nothing_that_was_cloned_runs() {
    let hooks = [
        "post-checkout",
        "post-index-change",
        "reference-transaction",
    ];
    for (name, is_in_config) in [("clone-hooks-path", false), ("clone-hooks-config", true)] {
        let t = Test::new(name);
        let ran = t.s.root.join("ran");
        let body = format!("echo x >> '{}'", ran.display());
        for hook in hooks {
            t.s.write(format!("hooks/{hook}"), "");
            script(&t.s.repo.join("hooks").join(hook), &body);
        }
        t.s.commit_all();
        let evil = t.s.script("evil", &body);
        let in_config = hooks.map(|event| {
            let evil = evil.display();
            format!("[hook \"{event}-hook\"]\n\tevent = {event}\n\tcommand = '{evil}'\n")
        });
        // A relative folder is found among the files of the clone.
        let setting = if is_in_config {
            in_config.concat()
        } else {
            "[core]\n\thooksPath = hooks\n".to_string()
        };
        t.s.global_config(&setting);

        t.clone_it().unwrap();

        assert!(!ran.exists(), "{setting}");
        // A plain clone does run it, so the test shows something.
        let args = Args::new("clone").url(&t.from.url).path("plain");
        t.s.git.change(&t.s.root, &args).unwrap();
        assert!(ran.exists(), "{setting}");
    }
}

#[test]
fn submodules_are_said_to_be_there_and_not_fetched() {
    let t = Test::new("clone-submodules");
    let inner = t.s.nested("inner");
    let head =
        t.s.try_git_in(&inner, &["rev-parse", "HEAD"])
            .unwrap()
            .stdout;
    let head = String::from_utf8(head).unwrap();
    let url = format!("{FORGE}{}", inner.display());
    t.s.write(
        ".gitmodules",
        format!("[submodule \"sub\"]\n\tpath = sub\n\turl = {url}\n"),
    );
    t.s.git(&["add", ".gitmodules"]);
    let gitlink = Args::new("update-index")
        .opt("--add")
        .index_entry("160000", head.trim(), "sub");
    t.s.git.change(&t.s.repo, &gitlink).unwrap();
    t.s.git(&["commit", "--quiet", "--message=submodule"]);
    t.s.global_config("[submodule]\n\trecurse = true\n");

    let cloned = t.clone_it().unwrap();

    assert!(cloned.has_submodules);
    assert!(!cloned.path.join("sub/inside").exists());
    assert_eq!(t.connections(), 1);
}

#[test]
fn a_clone_that_fails_removes_what_it_made() {
    let t = Test::new("clone-fails");
    let git = t.s.git_after(
        r#"case " $* " in
*" clone "*)
    mkdir -p thing && echo half > thing/half
    echo "fatal: it broke in $PWD/thing" >&2
    exit 128 ;;
esac"#,
    );

    let failed = t.clone_with(&git, &Cancel::new()).unwrap_err();

    assert_eq!(
        failed,
        CloneError::Failed("Git could not clone it: it broke in the new folder/thing".into())
    );
    assert!(t.there().is_empty());
}

#[test]
fn cancelling_leaves_nothing_behind() {
    let t = Test::new("clone-cancel");
    fs::write(t.s.root.join("hangs"), "").unwrap();
    let cancel = Cancel::new();

    let stopped = thread::scope(|scope| {
        let clone = scope.spawn(|| t.clone_with(&t.s.git, &cancel));
        wait_for(&t.s.root.join("waiting"));
        // Git has made its folders by now.
        assert_eq!(t.there().len(), 1);
        cancel.cancel();
        clone.join().unwrap()
    });

    assert_eq!(stopped, Err(CloneError::Stopped));
    assert!(t.there().is_empty());
}

#[test]
fn a_stop_after_git_has_ended_still_counts() {
    let t = Test::new("clone-late-stop");
    let (made, target) = (t.s.root.join("made"), t.s.root.join("target"));
    fs::create_dir_all(&made).unwrap();
    let cancel = Cancel::new();
    cancel.cancel();

    let moved = move_to(&made, &target, "thing", &cancel);

    assert_eq!(moved, Err(CloneError::Stopped));
    assert!(made.exists() && !target.exists());
}

/// Rook or the PC dies when Git has made the clone and it is not moved yet.
#[test]
fn what_a_crash_leaves_is_not_listed_as_a_repository() {
    let t = Test::new("clone-crash");
    fs::create_dir_all(&t.projects).unwrap();
    let own = OwnFolder::make(&t.projects).unwrap();
    clone_in(&t.s.git, &own.path, &t.from, &Cancel::new(), &mut |_| {}).unwrap();
    assert!(own.path.join("thing/.git").is_dir());

    assert_eq!(repos::list(&t.home).unwrap(), Vec::<PathBuf>::new());

    // It does not stand in the way of the next try, which leaves it alone.
    let cloned = t.clone_it().unwrap();
    assert_eq!(repos::list(&t.home).unwrap(), [cloned.path]);
    assert!(own.path.join("thing/f").is_file());
}

/// Somebody moves Rook's folder away and puts another at its name.
#[test]
fn a_folder_that_took_the_place_of_rooks_own_is_not_removed() {
    let take_away = "for f in .rook-clone-*; do mv \"$f\" aside || exit 1";
    for (name, replace) in [
        ("clone-swapped", "mkdir \"$f\" && echo keep > \"$f/keep\""),
        // A link is not followed.
        (
            "clone-linked",
            "mkdir ../linked && echo keep > ../linked/keep && ln -s \"$PWD/../linked\" \"$f\"",
        ),
    ] {
        let t = Test::new(name);
        t.meanwhile(&format!("{take_away}; {replace}; done; exit 1"));

        let failed = t.clone_it().unwrap_err();

        let CloneError::Left { folder, .. } = &failed else {
            panic!("{failed:?}");
        };
        assert!(folder.starts_with(".rook-clone-"), "{folder}");
        let kept = t.projects.join(folder).join("keep");
        assert_eq!(fs::read_to_string(kept).unwrap(), "keep\n");
        let message = failed.to_string();
        let said = format!("The folder ~/Documents/Projects/{folder} is still there");
        assert!(message.contains(&said), "{message}");
    }
}

#[test]
fn a_folder_of_rooks_own_that_was_moved_away_is_said_to_be_lost() {
    let t = Test::new("clone-moved");
    t.meanwhile("for f in .rook-clone-*; do mv \"$f\" moved || exit 1; done; exit 1");

    let failed = t.clone_it().unwrap_err();

    let CloneError::Lost { folder, .. } = &failed else {
        panic!("{failed:?}");
    };
    let message = failed.to_string();
    let said = format!("can't find its unfinished folder ~/Documents/Projects/{folder}");
    assert!(message.contains(&said), "{message}");
    assert!(!message.contains("othing was cloned"), "{message}");
    assert!(t.projects.join("moved").is_dir());

    // A stopped one claims no more than that.
    let stopped = CloneError::Lost {
        why: Box::new(CloneError::Stopped),
        folder: folder.clone(),
    };
    let message = stopped.to_string();
    assert!(message.starts_with("Stopped. Rook can't find"), "{message}");
}

/// The finished clone holds a link to a folder elsewhere, and is removed
/// because its name was taken meanwhile.
#[test]
fn a_link_in_what_is_removed_is_not_followed() {
    let t = Test::new("clone-link-inside");
    let outside = t.s.root.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("keep"), "keep").unwrap();
    symlink(&outside, t.s.repo.join("link")).unwrap();
    t.s.commit_all();
    t.meanwhile("mkdir thing || exit 1");

    let failed = t.clone_it();

    assert_eq!(fs::read_to_string(outside.join("keep")).unwrap(), "keep");
    assert_eq!(failed, Err(CloneError::Taken("thing".into())));
    assert_eq!(t.there(), ["thing"]);
}

#[test]
fn a_folder_that_cannot_be_removed_is_said_to_be_there() {
    let t = Test::new("clone-stuck");
    // Nothing can be taken out of a folder without the right to write in it.
    t.meanwhile(
        "for f in .rook-clone-*; do mkdir \"$f/stuck\" && echo x > \"$f/stuck/x\" && chmod 500 \"$f/stuck\"; done; exit 1",
    );

    let failed = t.clone_it().unwrap_err();

    let CloneError::Left { folder, .. } = &failed else {
        panic!("{failed:?}");
    };
    let stuck = t.projects.join(folder).join("stuck");
    fs::set_permissions(&stuck, Permissions::from_mode(0o700)).unwrap();
    assert!(stuck.join("x").is_file());
    let message = failed.to_string();
    assert!(message.contains("could not remove it safely"), "{message}");
}

#[test]
fn a_failure_is_told_in_plain_words_without_paths_of_this_pc() {
    let folder = Path::new("/home/user/Documents/Projects/.rook-clone-1");
    let said = |error| failed(Side::Forgejo, error, folder).to_string();
    let git = |message: &str| {
        said(GitError::Failed {
            code: Some(128),
            message: message.into(),
        })
    };

    let offline = git("ssh: connect to host h port 22: Connection timed out\nfatal: x");
    assert!(
        offline.starts_with("Forgejo can't be reached."),
        "{offline}"
    );
    let denied = git("ERROR: Repository not found.\nfatal: Could not read from remote repository.");
    assert!(
        denied.starts_with("Forgejo did not give this repository"),
        "{denied}"
    );
    // `gh` is GitHub's, so only a GitHub clone is told to look there.
    assert!(!denied.contains("gh auth"), "{denied}");
    let from_github = GitError::Failed {
        code: Some(128),
        message: "ERROR: Repository not found.\nfatal: Could not read from remote repository."
            .into(),
    };
    let from_github = failed(Side::GitHub, from_github, folder).to_string();
    assert!(from_github.contains("`gh auth status`"), "{from_github}");
    let other = git(&format!(
        "Cloning into 'thing'...\nfatal: could not create '{}/thing'",
        folder.display()
    ));
    assert_eq!(
        other,
        "Git could not clone it: could not create 'the new folder/thing'"
    );
    let full = git("error: copy-fd: write returned: No space left on device");
    assert_eq!(full, "Git could not clone it: the disk is full.");
    assert_eq!(
        git("something"),
        "Git could not clone it: it gave no reason."
    );
    let long = git(&format!("fatal: {}", "x".repeat(2 * WHY)));
    assert_eq!(long.len(), "Git could not clone it: ".len() + WHY);
    let escaped = git("fatal: a\u{1b}[31mred");
    assert!(!escaped.contains('\u{1b}'), "{escaped}");

    assert_eq!(said(GitError::Cancelled), "Stopped. Nothing was cloned.");
    assert!(said(GitError::TimedOut).contains("more than an hour"));
    assert!(said(GitError::SignInNeeded).contains("Rook never asks for"));
    let odd = said(GitError::BadPath("/home/someone".into()));
    assert!(!odd.contains("/home/someone"), "{odd}");
}
