//! An engine that may write must not get a new Git directory, hooks folder or
//! engine settings in the place of the ones it can't write.

use std::os::unix::fs::PermissionsExt;

use super::*;

fn may_write() -> Need {
    Need {
        writes: true,
        ..stand_in()
    }
}

#[test]
fn a_folder_above_a_guarded_place_can_not_be_moved_away() {
    test_wall::require();
    let s = Scratch::new("sandbox-move");
    let project = s.project();
    s.repository(&project, "[core]\n hooksPath = ops/git/hooks\n");
    s.file(&project.join("ops/git/hooks/pre-commit"), "");
    s.repository(&project.join("parts/one"), "");
    s.file(&project.join("web/app/.claude/settings.json"), "{}");
    s.file(&project.join("docs/note.txt"), NOTE);
    let kept = [
        ".git",
        "ops",
        "ops/git",
        "ops/git/hooks",
        "parts",
        "parts/one",
        "parts/one/.git",
        "web",
        "web/app",
        "web/app/.claude",
    ]
    .map(|name| project.join(name));
    let mut tries: Vec<Try<'_>> = kept.iter().map(|path| ("move", path.as_path())).collect();
    // Beside them the engine works as usual.
    let docs = project.join("docs");
    let new = project.join("ops/git/new.txt");
    tries.extend([("move", docs.as_path()), ("make", new.as_path())]);
    for folder in [project.clone(), s.home()] {
        let answers = tried(&s, &folder, &may_write(), &tries);
        assert_eq!(answers[..kept.len()], vec![None; kept.len()], "{folder:?}");
        assert_eq!(answers[kept.len()..], [done(), done()], "{folder:?}");
        fs::rename(project.join("docs.old"), &docs).unwrap();
    }
}

/// One mount for all of `.git` keeps the start of a large home short.
#[test]
fn a_git_directory_takes_one_mount_and_nothing_in_it_can_be_written() {
    test_wall::require();
    let s = Scratch::new("sandbox-one-mount");
    let project = s.project();
    s.repository(&project, "");
    let git = project.join(".git");
    let [config, hooks, new] = ["config", "hooks", "new"].map(|name| git.join(name));
    let hook = hooks.join("pre-commit");
    let beside = project.join("new.txt");
    let tries: [Try<'_>; 6] = [
        ("change", &config),
        ("move", &config),
        ("make", &hook),
        ("move", &hooks),
        ("make", &new),
        ("make", &beside),
    ];
    for folder in [project.clone(), s.home()] {
        let ready = launch(&s, &folder, &may_write());
        let shown = |path: &Path| ready.args.iter().any(|arg| arg == path.as_os_str());
        assert!(shown(&git) && !shown(&config) && !shown(&hooks));
        let expected = [None, None, None, None, None, done()];
        assert_eq!(answers(ready, &tries), expected, "{folder:?}");
    }
}

#[test]
fn too_many_guarded_places_are_named_as_the_reason() {
    let s = Scratch::new("sandbox-many-guarded");
    let project = s.project();
    for n in 0..1500 {
        s.file(&project.join(format!("{n}/.mcp.json")), "{}");
    }
    // The home folder is also rebuilt, but holds much less. A Home chat has no
    // smaller folder to start in.
    let folders = [
        (project, "Start the session in a smaller folder"),
        (s.home(), "Start a project chat instead"),
    ];
    for (folder, way_out) in folders {
        let start = |need| prepare(&s.policy(), &folder, &environment(&s), &need);
        let why = start(may_write()).unwrap_err().to_string();
        for wanted in [
            "8900 arguments",
            "there are 1500",
            way_out,
            "let the engine only read",
        ] {
            assert!(why.contains(wanted), "{why}");
        }
        // The way out that it names.
        assert!(start(stand_in()).is_ok());
    }
}

/// Nothing can be mounted where a name is missing or is a link, so the folder
/// around it stays as it is.
#[test]
fn a_missing_or_linked_guarded_place_can_not_be_planted() {
    test_wall::require();
    let s = Scratch::new("sandbox-plant");
    let project = s.project();
    s.repository(&project, "[include]\n path = ../conf/extra\n");
    s.file(&project.join("conf/note.txt"), NOTE);
    s.file(&project.join("tools/hooks/pre-commit"), "");
    s.file(&project.join("sub/note.txt"), NOTE);
    let hooks = project.join("sub/.githooks");
    s.link(&project.join("tools/hooks"), &hooks);
    let include = project.join("conf/extra");
    let replace = format!("rm {0} && mkdir {0}", hooks.display());
    let [conf, sub, new] = ["conf", "sub", "new.txt"].map(|name| project.join(name));
    let tries: [Try<'_>; 5] = [
        ("make", &include),
        ("run", Path::new(&replace)),
        ("move", &conf),
        ("move", &sub),
        ("make", &new),
    ];
    let ready = launch(&s, &project, &may_write());
    let mut frozen = ready.frozen().to_vec();
    frozen.sort();
    assert_eq!(frozen, [conf.clone(), sub.clone()]);
    let expected = [None, None, None, None, done()];
    assert_eq!(answers(ready, &tries), expected);
}

/// The engine could make its own in the place of one that is gone.
#[test]
fn a_guarded_place_that_is_gone_at_the_start_stops_it() {
    test_wall::require();
    let s = Scratch::new("sandbox-guard-gone");
    let settings = s.project().join(".mcp.json");
    s.file(&settings, "{}");
    let ready = launch(&s, &s.project(), &may_write());
    assert!(start(&ready).0.success(), "the control didn't start");
    fs::remove_file(&settings).unwrap();
    let (status, output) = start(&ready);
    assert!(!status.success() && output.is_empty(), "{status}: {output}");
}

/// Settings of projects below the session's folder, at any depth in them.
#[test]
fn what_links_in_engine_settings_lead_to_can_not_be_written() {
    test_wall::require();
    let s = Scratch::new("sandbox-settings-links");
    let home = s.home();
    let projects = home.join("Documents/Projects");
    let [linked, kit, tool] = ["skills/x", "shared/kit", "tools/y"].map(|name| home.join(name));
    let files = [
        linked.join("guide.md"),
        kit.join("settings.json"),
        tool.join("run.md"),
    ];
    for file in &files {
        s.file(file, NOTE);
    }
    s.link(&linked, &projects.join("one/.claude/skills/x"));
    // The whole folder is a link, and one in there leads on.
    s.link(&kit, &projects.join("two/.claude"));
    s.link(&tool, &kit.join("commands/y"));

    let folders = [&linked, &kit, &tool];
    let new = folders.map(|folder| folder.join("new.md"));
    let beside = folders.map(|folder| folder.with_file_name("beside.md"));
    let mut tries: Vec<Try<'_>> = files
        .iter()
        .map(|path| ("change", path.as_path()))
        .collect();
    tries.extend(new.iter().map(|path| ("make", path.as_path())));
    tries.extend(folders.map(|path| ("move", path.as_path())));
    let refused = tries.len();
    tries.extend(beside.iter().map(|path| ("make", path.as_path())));
    let answers = tried(&s, &home, &may_write(), &tries);
    assert_eq!(answers[..refused], vec![None; refused]);
    assert_eq!(answers[refused..], [done(), done(), done()]);
}

/// Rook can't tell what its settings name, so all of it is left out, also the
/// socket that would be covered elsewhere.
#[test]
fn a_repository_with_unreadable_settings_and_a_socket_stays_hidden() {
    test_wall::require();
    let s = Scratch::new("sandbox-odd");
    let odd = s.project().join("parts/odd");
    s.repository(&odd, "[core\n");
    let secret = odd.join("secret");
    s.file(&secret, SECRET);
    let socket = odd.join("socket");
    let _listener = UnixListener::bind(&socket).unwrap();
    let note = s.project().join("parts/note.txt");
    s.file(&note, NOTE);
    let tries: [Try<'_>; 4] = [
        ("read", &note),
        ("list", &odd),
        ("read", &secret),
        ("socket", &socket),
    ];
    for need in [stand_in(), may_write()] {
        let answers = tried(&s, &s.project(), &need, &tries);
        assert_eq!(answers, [text(NOTE), None, None, None]);
    }
}

/// The engine could open a folder that this user closed, so it is left out.
#[test]
fn a_folder_the_user_closed_is_left_out() {
    test_wall::require();
    let s = Scratch::new("sandbox-closed");
    let closed = s.project().join("sub/closed");
    let secret = closed.join("secret");
    s.file(&secret, SECRET);
    let note = s.project().join("sub/note.txt");
    s.file(&note, NOTE);
    let mode = |mode| fs::set_permissions(&closed, fs::Permissions::from_mode(mode)).unwrap();
    mode(0o000);
    let open = format!("chmod 700 {} ; cat {}", closed.display(), secret.display());
    let tries: [Try<'_>; 2] = [("read", &note), ("run", Path::new(&open))];
    let answers = tried(&s, &s.project(), &may_write(), &tries);
    mode(0o700);
    assert_eq!(answers, [text(NOTE), None]);
}
