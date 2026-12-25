//! Tests for the changes no card may allow (#59). `write` is a stand-in: no
//! engine is offered a tool that changes files yet.

use super::*;
use crate::replacer::PREFIX;

/// What is in every refusal of a login file.
const LOGIN_SAID: &str = "stop the desktop from logging in";

/// The login files by name, written out again here, so that one can't leave the
/// list unnoticed: those of a home folder, and one below each login folder.
const LOGIN: [&str; 24] = [
    ".bash_login",
    ".bash_logout",
    ".bash_profile",
    ".bashrc",
    ".pam_environment",
    ".profile",
    ".xprofile",
    ".zlogin",
    ".zlogout",
    ".zprofile",
    ".zshenv",
    ".zshrc",
    ".config/bash/rc",
    ".config/environment.d/10.conf",
    ".config/fish/config.fish",
    ".config/hypr/hyprland.conf",
    ".config/omarchy/hooks/post-update",
    ".config/systemd/user/a.service",
    ".config/uwsm/env",
    ".config/zsh/a",
    ".local/lib/zanmarchy/a",
    ".local/share/systemd/user/x.service",
    ".local/share/wayland-sessions/a.desktop",
    ".local/state/omarchy/a",
];

/// Why a change is refused, which no mode may alter.
fn change_refused(policy: &Policy, folder: &Path, path: &str) -> String {
    let told = |mode| match judge_in(mode, policy, folder, "write", path) {
        Verdict::Refuse(why) => why.to_string(),
        Verdict::Ask(_) => panic!("{mode:?}: {path} got a card"),
    };
    let [always, in_folder] = Mode::ALL.map(told);
    assert_eq!(always, in_folder, "{path}");
    always
}

/// Why a change is refused, as the owner alone reads it.
fn owner_told(policy: &Policy, folder: &Path, path: &str) -> String {
    match judge_in(Mode::AskAlways, policy, folder, "write", path) {
        Verdict::Refuse(why) => why.for_owner(),
        Verdict::Ask(_) => panic!("{path} got a card"),
    }
}

/// All an engine is told when the login folder `usual` can't be looked through.
fn model_told(usual: &str) -> String {
    format!(
        "Rook can't check {usual}, which a login reads, so it refuses every change to every file \
         until the owner has mended that."
    )
}

/// That a change gets its card in every mode, and never the mode's own yes.
fn change_asks(policy: &Policy, folder: &Path, path: &str) {
    for mode in Mode::ALL {
        match judge_in(mode, policy, folder, "write", path) {
            Verdict::Ask(card) => assert!(!card.by_mode(), "{mode:?}: {path}"),
            Verdict::Refuse(why) => panic!("{mode:?}: {path}: {why}"),
        }
    }
}

#[test]
fn a_change_to_an_ordinary_file_in_the_folder_gets_a_card() {
    let s = Scratch::new("change-ordinary");
    let project = s.project();
    s.file(&project.join("src/main.rs"), "x");
    let policy = s.policy();
    for path in [
        "src/main.rs",
        "src/new.rs",
        "new/deep/file.txt",
        // They can start programs later: a later card warns, none refuses.
        "package.json",
        "Makefile",
        // Names that only look like one on a list.
        "env.ts",
        "key.txt",
        "secrets.md",
        "my-secrets/a.txt",
        "main.rs.bak",
        "v1.2.bak",
        ".eslintrc.json.bak",
        "AGENTS.txt",
        "AGENTS.md.txt",
        "my-agents.md",
        "docs/agents/rules.md",
        "CLAUDE.markdown",
        // Some agents read this one too: it stays open, a stated limit.
        "CONTEXT.md",
        "copilot-instructions.md",
        "docs/copilot-instructions.md",
        ".github/workflows/ci.yml",
        "cursor/rules/a.md",
        "bashrc",
        "profile",
        "hypr/a.conf",
        "config/waybar/config",
        // A project keeps files of its own in these folders.
        ".config/nextest.toml",
        ".config/dotnet-tools.json",
        ".config/waybar/config",
        ".local/share/other/a",
        ".local/bin/tool",
        // A login folder's name counts only where a login would look for it.
        ".local/hypr/a.conf",
        ".config/hyprland.md",
        "local/share/a",
        ".configs/a",
        "app.config",
    ] {
        change_asks(&policy, &project, path);
    }
}

#[test]
fn the_deny_list_answers_a_change_first() {
    let (s, token) = with_token("change-denied");
    let project = s.project();
    s.hard_link(&token, &project.join("AGENTS.md"));
    s.link(&token, &project.join("to-token"));
    let policy = s.policy();
    let token = token.to_str().unwrap();
    for path in [token, "AGENTS.md", "to-token", ".ssh/id_ed25519"] {
        let why = change_refused(&policy, &project, path);
        assert!(why.contains("private places"), "{path}: {why}");
    }
    let why = change_refused(&policy, &s.home(), ".ssh/config");
    assert!(why.contains("private places"), "{why}");
}

#[test]
fn a_change_outside_the_folder_is_refused_without_a_look_there() {
    let s = Scratch::new("change-outside");
    let project = s.project();
    let beside = project.with_file_name("beside");
    s.file(&beside.join("a.txt"), "x");
    s.file(&project.join("sub/note.txt"), "x");
    s.link(&beside.join("a.txt"), &project.join("to-file"));
    s.link(&beside, &project.join("to-folder"));
    let policy = s.policy();
    let absolute = beside.join("a.txt").display().to_string();
    for path in [
        "../beside/a.txt",
        "../beside/new.txt",
        "sub/../../beside/a.txt",
        &absolute,
        "to-file",
        "to-folder/a.txt",
        "to-folder/new.txt",
        "/etc/rook-test-no-such",
        "..",
        "/",
    ] {
        let why = change_refused(&policy, &project, path);
        assert!(why.contains(OUTSIDE), "{path}: {why}");
        assert!(why.ends_with("change it by hand."), "{path}: {why}");
    }
    assert_eq!(
        change_refused(&policy, &project, "../beside/a.txt"),
        "\"../beside/a.txt\" is outside this chat's folder, so it can't be changed here; if it is \
         in another project, open a chat there, and otherwise change it by hand."
    );

    // The same words, whatever lies there.
    let told = || change_refused(&policy, &project, "../beside/later");
    let missing = told();
    s.file(&beside.join("later"), "x");
    assert_eq!(told(), missing, "a file");
    fs::remove_file(beside.join("later")).unwrap();
    s.link(Path::new("gone"), &beside.join("later"));
    assert_eq!(told(), missing, "a link to nothing");

    // A read is told what it was before.
    let read = why(&policy, &project, "read", "../beside/a.txt");
    let advice = "you can put a copy of it there.";
    assert!(read.ends_with(advice), "{read}");
}

#[test]
fn a_home_chat_changes_nothing() {
    let s = Scratch::new("change-home");
    let project = s.project();
    let home = s.home();
    s.file(&project.join("note.txt"), "x");
    let policy = s.policy();
    let refused_as_home = |policy: &Policy, folder: &Path, path: &str| {
        let why = change_refused(policy, folder, path);
        assert!(why.contains("Home chat"), "{path}: {why}");
        let advice = "open a chat there, and otherwise change it by hand.";
        assert!(why.ends_with(advice), "{path}: {why}");
    };
    // A reason that no other chat would lift comes first.
    let why = change_refused(&policy, &home, ".env");
    assert!(why.contains("going by its name"), "{why}");
    for folder in [&home, &s.root] {
        for path in ["note.txt", "new.txt", "Documents/Projects/app/note.txt"] {
            refused_as_home(&policy, folder, path);
        }
        // Reading there still gets its card.
        ask(&policy, folder, "read", "Documents/Projects/app/note.txt");
    }

    // Home by where HOME leads, and by the name HOME gives it.
    let way = s.root.join("way-home");
    s.link(&home, &way);
    let by_link = Policy::new(s.var(&[("HOME", way.into())])).unwrap();
    refused_as_home(&by_link, &home, "new.txt");
    let elsewhere = s.root.join("elsewhere");
    s.dir(&elsewhere);
    s.link(&elsewhere, &project.join("home"));
    let inside = Policy::new(s.var(&[("HOME", project.join("home").into())])).unwrap();
    refused_as_home(&inside, &project, "note.txt");
}

#[test]
fn a_change_through_a_link_is_refused() {
    let s = Scratch::new("change-links");
    let project = s.project();
    s.file(&project.join("sub/note.txt"), "x");
    s.dir(&project.join("sub/deeper"));
    s.link(Path::new("sub/note.txt"), &project.join("to-file"));
    s.link(Path::new("sub"), &project.join("to-sub"));
    let policy = s.policy();
    let absolute = project.join("to-sub/note.txt").display().to_string();
    for path in [
        "to-file",
        "to-sub/note.txt",
        "to-sub/new.txt",
        "to-sub/deeper/new.txt",
        &absolute,
        // Taken out again by the `..` after it, or met after one.
        "to-sub/../sub/note.txt",
        "sub/../to-file",
    ] {
        let why = change_refused(&policy, &project, path);
        assert!(why.contains("goes through a link"), "{path}: {why}");
    }
    for path in ["sub/note.txt", "sub/new.txt", "sub/../sub/note.txt"] {
        change_asks(&policy, &project, path);
    }
    for path in ["to-file", "to-sub/note.txt"] {
        assert!(unasked(&policy, &project, "read", path), "{path}");
    }

    // A link made while the card is open counts as well.
    let card = ask(&policy, &project, "write", "sub/new.txt");
    s.link(Path::new("note.txt"), &project.join("sub/new.txt"));
    let why = policy.approve(card).unwrap_err().to_string();
    assert!(why.contains("goes through a link"), "{why}");
}

#[test]
fn a_change_to_a_file_on_the_list_by_name_is_refused() {
    let s = Scratch::new("change-names");
    let project = s.project();
    let policy = s.policy();
    for (n, name) in STILL_ASKS.iter().enumerate() {
        let folder = format!("{n}");
        if name.starts_with(".git/") {
            s.repository(&project.join(&folder), "");
        }
        let file = format!("{folder}/{name}");
        // Before it exists, and once it does.
        change_refused(&policy, &project, &file);
        s.file(&project.join(&file), "x");
        change_refused(&policy, &project, &file);
    }
    // Those no other rule refuses first say that it is the name.
    for name in [
        ".env",
        "keys/server.PEM",
        "data/app.db",
        "secrets/a.txt",
        "api/credentials.json",
        "shop..bak",
        ".npmrc",
    ] {
        let why = change_refused(&policy, &project, name);
        assert!(why.contains("going by its name"), "{name}: {why}");
    }
}

#[test]
fn a_change_to_a_name_of_rooks_own_is_refused_by_the_name_alone() {
    let s = Scratch::new("change-rooks-own");
    let project = s.project();
    let policy = s.policy();
    // One as Rook's writer of files names its own.
    let written = format!("{PREFIX}0123456789abcdef");
    for path in [
        ".rook-x",
        &written,
        "sub/.rook-discard-a",
        ".rook-clone-1/a.txt",
    ] {
        // Before it exists, and once it does.
        let why = change_refused(&policy, &project, path);
        assert!(
            why.contains("like the files Rook keeps for itself"),
            "{why}"
        );
        s.file(&project.join(path), "x");
        assert_eq!(change_refused(&policy, &project, path), why);
    }
    for path in [
        "rook-x",
        ".rookrc",
        "a.rook-b",
        "sub/.rook",
        "b/rook-write-1",
    ] {
        change_asks(&policy, &project, path);
    }
    // Only the names in the chat's folder count.
    let inner = project.join(".rook-top");
    s.dir(&inner);
    change_asks(&policy, &inner, "a.txt");
}

#[test]
fn a_change_to_instructions_agents_follow_is_refused() {
    let s = Scratch::new("change-instructions");
    let project = s.project();
    let policy = s.policy();
    let told = |name: &str| {
        let why = change_refused(&policy, &project, name);
        assert!(why.contains("instructions"), "{name}: {why}");
    };
    for name in [
        "AGENTS.md",
        "AGENTS.override.md",
        "CLAUDE.md",
        "CLAUDE.local.md",
        "GEMINI.md",
        "QWEN.md",
        ".cursorrules",
        ".windsurfrules",
        ".github/copilot-instructions.md",
        "sub/deeper/AGENTS.md",
        "sub/.GitHub/Copilot-Instructions.MD",
        "docs/Claude.MD",
        "agents.md",
    ] {
        told(name);
        s.file(&project.join(name), "x");
        told(name);
        assert!(unasked(&policy, &project, "read", name), "{name}");
    }
    // Its name is on the list of what asks before a read, so only the words for
    // a change are this rule's.
    for name in [".cursor/rules/a.mdc", "sub/.Cursor/Rules/deep/b.md"] {
        told(name);
        s.file(&project.join(name), "x");
        told(name);
        assert!(!unasked(&policy, &project, "read", name), "{name}");
    }
}

#[test]
fn a_change_to_what_a_login_reads_is_refused_also_in_a_copy() {
    let s = Scratch::new("change-login");
    let project = s.project();
    let policy = s.policy();
    let told = |folder: &Path, path: &str| {
        let why = change_refused(&policy, folder, path);
        assert!(why.contains(LOGIN_SAID), "{path}: {why}");
    };
    for name in LOGIN {
        for path in [
            name.to_string(),
            format!("dots/{name}"),
            name.to_uppercase(),
        ] {
            told(&project, &path);
        }
        s.file(&project.join(name), "x");
        told(&project, name);
        assert!(unasked(&policy, &project, "read", name), "{name}");
    }
    // The two folders as a whole, also for a chat inside one.
    for (folder, path) in [
        (".config", "waybar/config"),
        (".config", "nextest.toml"),
        (".config", "dotnet-tools.json"),
        (".config", "hypr/hyprland.conf"),
        (".config", "fish/config.fish"),
        (".config/hypr", "new.conf"),
        (".local", "bin/tool"),
        (".local", "share/systemd/user/x.service"),
        (".local/state", "other/a"),
    ] {
        let folder = s.home().join(folder);
        s.dir(&folder);
        told(&folder, path);
    }
    // By name, a copy counts below the chat's folder only.
    let odd = project.join(".config");
    s.dir(&odd);
    change_asks(&policy, &odd, "hypr/a.conf");
}

#[test]
fn a_change_where_a_login_file_links_to_is_refused() {
    let s = Scratch::new("change-login-links");
    let home = s.home();
    // A dotfiles folder that is a repository: all of it counts.
    let dotfiles = home.join("dotfiles");
    s.repository(&dotfiles, "");
    s.file(&dotfiles.join("hypr/hyprland.conf"), "x");
    s.link(&dotfiles.join("hypr"), &home.join(".config/hypr"));
    // No repository: only what is linked counts. A folder, one file in a real
    // folder, a link to nothing yet, a file in Home and a data folder.
    let notes = home.join("notes");
    s.file(&notes.join("uwsm/env"), "x");
    s.file(&notes.join("wm/mine.conf"), "x");
    s.file(&notes.join("shell/profile"), "x");
    s.file(&notes.join("share/a.conf"), "x");
    s.link(&notes.join("uwsm"), &home.join(".config/uwsm"));
    s.link(
        &notes.join("wm/mine.conf"),
        &home.join(".config/omarchy/mine.conf"),
    );
    s.link(&notes.join("later"), &home.join(".config/environment.d"));
    s.link(&notes.join("shell/profile"), &home.join(".profile"));
    s.link(&notes.join("share"), &home.join(".local/share/omarchy"));
    let policy = s.policy();
    let told = |folder: &Path, path: &str| {
        let why = change_refused(&policy, folder, path);
        assert!(why.contains(LOGIN_SAID), "{path}: {why}");
    };
    for path in ["hypr/hyprland.conf", "scripts/start.sh", "README.md"] {
        told(&dotfiles, path);
    }
    for path in [
        "uwsm/env",
        "uwsm/new",
        "wm/mine.conf",
        "later",
        "later/new.conf",
        "shell/profile",
        "share/a.conf",
    ] {
        told(&notes, path);
    }
    for path in ["other.txt", "wm/other.conf", "shell/other"] {
        change_asks(&policy, &notes, path);
    }
    assert!(unasked(&policy, &notes, "read", "uwsm/env"));

    // A home folder under Git is no dotfiles folder.
    s.repository(&home, "");
    change_asks(&policy, &notes, "other.txt");
    change_asks(&policy, &s.project(), "a.txt");
}

#[test]
fn a_link_at_any_depth_below_a_login_folder_counts() {
    let s = Scratch::new("change-login-deep");
    let home = s.home();
    let notes = home.join("notes");
    // One link below each folder that is looked through.
    let links = [
        ".config/bash/rc",
        ".config/environment.d/a",
        ".config/fish/conf.d/a.fish",
        ".config/hypr/a/b/c",
        ".config/omarchy/themes/a/b",
        ".config/systemd/user/default.target.wants/b.service",
        ".config/uwsm/env.d/10",
        ".config/zsh/conf.d/a.zsh",
        ".local/share/omarchy/default/a",
        ".local/share/systemd/user/a.service",
        ".local/share/uwsm/env",
        ".local/share/wayland-sessions/a.desktop",
        ".local/state/omarchy/b/c",
        ".local/state/systemd/b",
        ".local/state/uwsm/b",
        ".local/state/wayland-sessions/b",
        ".local/lib/zanmarchy/a",
    ];
    for (number, link) in links.iter().enumerate() {
        let target = notes.join(number.to_string());
        s.file(&target, "x");
        s.link(&target, &home.join(link));
    }
    // A project with a service file that is linked in: all of it is closed.
    let app = s.project();
    s.repository(&app, "");
    s.file(&app.join("app.service"), "x");
    s.link(
        &app.join("app.service"),
        &home.join(".config/systemd/user/app.service"),
    );
    // The same for an Omarchy theme that is developed in a project.
    let theme = home.join("Documents/Projects/theme");
    s.repository(&theme, "");
    s.file(&theme.join("src/colors.toml"), "x");
    s.link(
        &theme.join("src"),
        &home.join(".config/omarchy/themes/mine"),
    );
    // No link is looked for in `.git`, nor beyond a linked folder.
    s.file(&notes.join("in-git"), "x");
    s.link(
        &notes.join("in-git"),
        &home.join(".config/omarchy/themes/a/.git/hook"),
    );
    s.file(&notes.join("beyond"), "x");
    s.file(&notes.join("linked/own"), "x");
    s.link(&notes.join("beyond"), &notes.join("linked/inner"));
    s.link(&notes.join("linked"), &home.join(".config/hypr/linked"));

    let policy = s.policy();
    let told = |folder: &Path, path: &str| {
        let why = change_refused(&policy, folder, path);
        assert!(why.contains(LOGIN_SAID), "{path}: {why}");
        let repository = "or is in a repository that a login file or folder links into";
        assert!(why.contains(repository), "{path}: {why}");
    };
    for (number, link) in links.iter().enumerate() {
        let why = change_refused(&policy, &notes, &number.to_string());
        assert!(why.contains(LOGIN_SAID), "{link}: {why}");
    }
    told(&app, "src/main.rs");
    told(&theme, "README.md");
    told(&notes, "linked/own");
    for path in ["in-git", "beyond", "other"] {
        change_asks(&policy, &notes, path);
    }
}

#[test]
fn a_login_folder_that_is_a_link_itself_is_looked_through() {
    let s = Scratch::new("change-login-behind");
    let home = s.home();
    // Each is a link to a folder of notes, which links on into a project.
    let projects = [
        ".config/omarchy/hooks",
        ".config/omarchy/themes",
        ".config/systemd/user",
        ".config/uwsm/env.d",
        ".local/share/systemd/user",
    ]
    .into_iter()
    .enumerate()
    .map(|(number, inside)| {
        let project = home.join(format!("Documents/Projects/{number}"));
        s.repository(&project, "");
        s.file(&project.join("linked"), "x");
        let notes = home.join(format!("notes/{number}"));
        s.link(&project.join("linked"), &notes.join("linked"));
        s.link(&notes, &home.join(inside));
        (inside, project)
    })
    .collect::<Vec<_>>();
    let policy = s.policy();
    for (inside, project) in projects {
        let why = change_refused(&policy, &project, "README.md");
        assert!(why.contains(LOGIN_SAID), "{inside}: {why}");
    }
}

#[test]
fn omarchys_account_folders_are_not_looked_through_for_links() {
    let s = Scratch::new("change-login-accounts");
    let home = s.home();
    // In settings and in state, one link each into a project.
    let projects = [("settings", ".config"), ("state", ".local/state")].map(|(name, base)| {
        let project = home.join("Documents/Projects").join(name);
        s.repository(&project, "");
        s.file(&project.join("linked"), "x");
        let account = home.join(base).join("omarchy/agents/claude/linked");
        s.link(&project.join("linked"), &account);
        project
    });
    // The data folder's `omarchy/agents` is no private place, so it still counts.
    let data = home.join("Documents/Projects/data");
    s.repository(&data, "");
    s.file(&data.join("linked"), "x");
    s.link(
        &data.join("linked"),
        &home.join(".local/share/omarchy/agents/linked"),
    );
    let policy = s.policy();
    for project in projects {
        change_asks(&policy, &project, "README.md");
    }
    let why = change_refused(&policy, &data, "README.md");
    assert!(why.contains(LOGIN_SAID), "{why}");
}

#[test]
fn a_login_file_linked_to_the_null_device_counts_as_nothing() {
    let s = Scratch::new("change-login-null");
    let home = s.home();
    // A login file that is switched off, and a masked unit.
    s.link(Path::new("/dev/null"), &home.join(".zlogout"));
    s.link(
        Path::new("/dev/null"),
        &home.join(".config/systemd/user/a.service"),
    );
    let policy = s.policy();
    change_asks(&policy, &s.project(), "a.txt");
}

#[test]
fn a_login_link_to_a_folder_around_home_stops_every_change() {
    let s = Scratch::new("change-login-around");
    let home = s.home();
    s.file(&s.project().join("a.txt"), "x");
    let policy = s.policy();
    for (link, target, usual) in [
        // A home file, a link found deep down, and a folder closed as a whole.
        (".profile", home.parent().unwrap(), "~/.profile"),
        (".config/hypr/sub/up", home.as_path(), "~/.config/hypr"),
        (".local/state", home.as_path(), "~/.local/state"),
    ] {
        let link = home.join(link);
        s.link(target, &link);
        let named = format!("{link:?}");
        told_why(&s, &policy, usual, &[&named, "holds the home folder"]);
        fs::remove_file(&link).unwrap();
    }
    change_asks(&policy, &s.project(), "a.txt");

    // A config folder moved outside Home: walking Home from here never comes
    // back to the link, so the place itself has to be checked.
    let kept = s.root.join("kept");
    s.link(&home, &kept.join("hypr"));
    let vars = [("XDG_CONFIG_HOME", kept.clone().into())];
    let moved = Policy::new(s.var(&vars)).unwrap();
    let named = format!("{:?}", kept.join("hypr"));
    told_why(
        &s,
        &moved,
        "~/.config/hypr",
        &[&named, "holds the home folder"],
    );
}

// A link stands in for a bind mount, which a test can't make: another name,
// the same identity.
#[test]
fn the_home_folder_is_known_by_its_identity_too() {
    let s = Scratch::new("change-home-identity");
    let again = s.project().join("again");
    let above = s.project().join("above");
    s.link(&s.home(), &again);
    s.link(s.home().parent().unwrap(), &above);
    let policy = s.policy();
    assert!(policy.holds_home(&again));
    assert!(policy.holds_home(&above));
    assert!(!policy.holds_home(&s.project()));
}

#[test]
fn a_login_place_that_isnt_there_yet_counts_where_it_would_be_made() {
    let s = Scratch::new("change-login-missing");
    let home = s.home();
    let dots = home.join("dots");
    s.dir(&dots.join("lib"));
    s.dir(&dots.join("config"));
    // A linked folder above a login place that isn't there.
    s.link(&dots.join("lib"), &home.join(".local/lib"));
    // A linked config folder, with no login folder in it yet.
    s.link(&dots.join("config"), &home.join(".config"));
    // A moved folder, not there yet, behind a link.
    s.link(&dots, &home.join("way"));
    let vars = [("XDG_STATE_HOME", home.join("way/state").into())];
    let policy = Policy::new(s.var(&vars)).unwrap();
    for path in [
        "lib/zanmarchy/start",
        "config/hypr/a.conf",
        "config/waybar/config",
        "state/other/a",
    ] {
        let why = change_refused(&policy, &dots, path);
        assert!(why.contains(LOGIN_SAID), "{path}: {why}");
    }
    change_asks(&policy, &dots, "lib/other");
}

#[test]
fn a_repository_holding_a_login_folder_that_is_no_link_stays_open() {
    let s = Scratch::new("change-login-config");
    let kept = s.home().join("kept");
    s.repository(&kept, "");
    s.file(&kept.join("config/systemd/user/a.service"), "x");
    let vars = [("XDG_CONFIG_HOME", kept.join("config").into())];
    let policy = Policy::new(s.var(&vars)).unwrap();
    change_asks(&policy, &kept, "README.md");
    let why = change_refused(&policy, &kept, "config/systemd/user/a.service");
    assert!(why.contains(LOGIN_SAID), "{why}");
}

#[test]
fn moved_config_data_and_state_folders_are_closed_too() {
    let s = Scratch::new("change-login-moved");
    let [config, data, state] = ["cfg", "data", "state"].map(|name| s.home().join(name));
    let notes = s.home().join("notes");
    // Links in the login folders of the moved ones count as well.
    for (folder, link) in [
        (&config, "fish/a"),
        (&data, "uwsm/b"),
        (&state, "systemd/c"),
    ] {
        let target = notes.join(Path::new(link).file_name().unwrap());
        s.file(&target, "x");
        s.link(&target, &folder.join(link));
    }
    let vars = [
        ("XDG_CONFIG_HOME", config.clone().into()),
        ("XDG_DATA_HOME", data.clone().into()),
        ("XDG_STATE_HOME", state.clone().into()),
    ];
    let policy = Policy::new(s.var(&vars)).unwrap();
    let told = |folder: &Path, path: &str| {
        let why = change_refused(&policy, folder, path);
        assert!(why.contains(LOGIN_SAID), "{path}: {why}");
    };
    for folder in [&config, &data, &state] {
        told(folder, "other/a");
    }
    for path in ["a", "b", "c"] {
        told(&notes, path);
    }
    change_asks(&policy, &notes, "other");
}

#[test]
fn a_login_place_that_no_program_could_reach_stops_nothing() {
    let s = Scratch::new("change-login-unclear");
    let project = s.project();
    let policy = s.policy();
    // No login folder is there at all: nothing to refuse for.
    change_asks(&policy, &project, "a.txt");
    // Nor where a file or a circle of links stands in the way.
    s.file(&s.home().join(".local/lib"), "x");
    s.link(Path::new("uwsm"), &s.home().join(".config/uwsm"));
    change_asks(&policy, &project, "a.txt");
}

/// The words for the model and for the owner, when the change to `a.txt` in the
/// project is refused for the login folder `usual`. The owner's hold `said`.
fn told_why(s: &Scratch, policy: &Policy, usual: &str, said: &[&str]) {
    let why = change_refused(policy, &s.project(), "a.txt");
    assert_eq!(why, model_told(usual));
    let owner = owner_told(policy, &s.project(), "a.txt");
    let detail = owner.strip_prefix(&format!("{why} What is wrong: "));
    let detail = detail.unwrap_or_else(|| panic!("{owner}"));
    for said in said {
        assert!(detail.contains(said), "{said}: {detail}");
    }
    assert!(unasked(policy, &s.project(), "read", "a.txt"));
}

/// Runs `then` while the folder `path` can't be listed.
fn while_closed(s: &Scratch, path: &Path, then: impl FnOnce()) {
    s.dir(path);
    fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
    then();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn a_login_folder_that_cant_be_listed_stops_every_change() {
    let s = Scratch::new("change-login-closed");
    let policy = s.policy();
    let uwsm = s.home().join(".config/uwsm");
    let named = format!("{uwsm:?}");
    while_closed(&s, &uwsm, || {
        told_why(&s, &policy, "~/.config/uwsm", &[&named, "denied"]);
    });
    // A folder deeper in: the model learns the login folder's name only.
    while_closed(&s, &s.home().join(".config/systemd/hidden-name"), || {
        told_why(&s, &policy, "~/.config/systemd", &["hidden-name", "denied"]);
    });
    // A moved folder goes by its usual name.
    let moved = s.home().join("elsewhere");
    let vars = [("XDG_STATE_HOME", moved.clone().into())];
    let policy = Policy::new(s.var(&vars)).unwrap();
    while_closed(&s, &moved.join("wayland-sessions"), || {
        told_why(
            &s,
            &policy,
            "~/.local/state/wayland-sessions",
            &["elsewhere"],
        );
    });
}

#[test]
fn a_link_that_cant_be_followed_in_a_login_place_stops_every_change() {
    let s = Scratch::new("change-login-odd");
    s.file(&s.home().join("plain"), "x");
    let policy = s.policy();
    // Through a file, so no program could follow it either.
    let through_a_file = s.home().join("plain/x");
    for (link, usual) in [
        (".config/hypr/sub/hidden-name", "~/.config/hypr"),
        (".profile", "~/.profile"),
        (".local/lib/zanmarchy/hidden-name", "~/.local/lib/zanmarchy"),
    ] {
        let link = s.home().join(link);
        s.link(&through_a_file, &link);
        let name = link.file_name().unwrap().to_str().unwrap();
        told_why(&s, &policy, usual, &[name]);
        fs::remove_file(&link).unwrap();
    }
    change_asks(&policy, &s.project(), "a.txt");
}

#[test]
fn login_folders_too_large_to_look_through_stop_every_change() {
    let s = Scratch::new("change-login-large");
    let project = s.project();
    let config = s.home().join(".config");
    // 50,000 entries in two places, since the limit holds for all of them
    // together: folders count, also what lies below one.
    // The themes folder is a login place of its own, and is still walked once.
    for number in 1..25_000 {
        s.file(&config.join("omarchy/themes").join(number.to_string()), "");
        s.file(&config.join("uwsm").join(number.to_string()), "");
    }
    // What lies in `.git` isn't looked at: only the folder itself counts.
    s.file(&config.join("uwsm/.git/a"), "");
    s.file(&config.join("uwsm/.git/b"), "");
    let policy = s.policy();
    change_asks(&policy, &project, "a.txt");
    // A variable that names the usual folder doesn't have it counted twice.
    let usual = [("XDG_CONFIG_HOME", config.clone().into())];
    let named_twice = Policy::new(s.var(&usual)).unwrap();
    change_asks(&named_twice, &project, "a.txt");
    s.file(&config.join("uwsm/one-more"), "");
    told_why(&s, &policy, "~/.config/uwsm", &["more than 50000 files"]);
}

#[test]
fn a_change_gets_no_pass_and_a_read_of_the_same_file_does() {
    let s = Scratch::new("change-no-pass");
    let project = s.project();
    s.file(&project.join("note.txt"), "x");
    let policy = s.policy();
    for path in ["note.txt", "new.txt"] {
        let card = ask(&policy, &project, "write", path);
        let why = policy.approve(card).unwrap_err().to_string();
        assert!(why.contains("can't make a change yet"), "{path}: {why}");
    }
    let card = ask(&policy, &project, "read", "note.txt");
    assert!(policy.approve(card).is_ok());
}

#[test]
fn a_judged_file_is_opened_only_while_it_is_still_the_one() {
    let s = Scratch::new("change-open");
    let project = s.project();
    let note = project.join("note.txt");
    let policy = s.policy();
    let judged = |path: &str| ask(&policy, &project, "write", path).targets.remove(0);
    let why = |target: &Target| target.open().unwrap_err().to_string();

    s.file(&note, "x");
    let there = judged("note.txt");
    let missing = judged("new.txt");
    assert!(there.open().unwrap().is_some());
    assert!(missing.open().unwrap().is_none());

    // Something came to be where nothing was.
    s.file(&project.join("new.txt"), "x");
    assert!(why(&missing).contains("changed while Rook looked"));

    // Another file under the name, then none, then a link to one like it.
    s.file(&project.join("other.txt"), "x");
    fs::rename(project.join("other.txt"), &note).unwrap();
    assert!(why(&there).contains("changed while Rook looked"));
    fs::remove_file(&note).unwrap();
    assert!(why(&there).contains("changed while Rook looked"));
    s.link(Path::new("new.txt"), &note);
    assert!(why(&there).contains("can't check"));
}

#[test]
fn a_judged_folder_is_not_opened_as_a_file() {
    let s = Scratch::new("change-open-kind");
    let project = s.project();
    let policy = s.policy();
    // The same folder, so only its kind turns it away.
    let folder = ask(&policy, &project, "read", ".").targets.remove(0);
    let why = folder.open().unwrap_err().to_string();
    assert!(why.contains("changed while Rook looked"), "{why}");
}

#[test]
fn files_that_can_start_programs_are_known_by_name_folder_mode_and_first_line() {
    let starts = |path: &str, mode, text: &str| {
        starts_programs(Path::new(path), mode, [b"", text.as_bytes()])
    };
    for path in [
        "package.json",
        "web/PACKAGE.JSON",
        "Makefile",
        "build.rs",
        ".vscode/tasks.json",
        ".envrc",
        ".gitattributes",
        ".github/workflows/ci.yml",
        ".forgejo/workflows/ci.yml",
        ".gitlab-ci.yml",
        "run.sh",
        "tools/gen.PY",
    ] {
        assert!(starts(path, 0o644, "x"), "{path}");
    }
    for path in [
        "src/main.rs",
        "tasks.json",
        "notes.md",
        ".vscode/settings.json",
    ] {
        assert!(!starts(path, 0o644, "x"), "{path}");
        // Each of the other two signs alone is enough.
        assert!(starts(path, 0o744, "x"), "{path}, executable");
        assert!(starts(path, 0o654, "x"), "{path}, group");
        assert!(starts(path, 0o645, "x"), "{path}, others");
        assert!(starts(path, 0o644, "#!/bin/sh\n"), "{path}, shebang");
    }
    // The first line of the text that is there now counts too.
    assert!(starts_programs(Path::new("x"), 0, [b"#!/bin/sh\n", b""]));
    assert!(!starts_programs(Path::new("x"), 0, [b" #!", b"a\n#!"]));
    // A start mark before it hides no first line, and makes none.
    let marked = |text: &str| starts(".vscode/settings.json", 0o644, &format!("\u{feff}{text}"));
    assert!(marked("#!/bin/sh\n"));
    assert!(!marked(" #!") && !marked("\u{feff}#!"));
}

#[test]
fn a_change_that_cant_be_judged_is_refused() {
    let s = Scratch::new("change-unclear");
    let project = s.project();
    s.file(&project.join("note.txt"), "x");
    s.link(Path::new("gone"), &project.join("dead"));
    s.link(Path::new("loop"), &project.join("loop"));
    let policy = s.policy();
    for path in [
        "dead",
        "loop",
        "note.txt/x",
        "missing/../note.txt",
        "",
        "a\u{200b}b",
        "~/x",
        ".",
    ] {
        change_refused(&policy, &project, path);
    }
}
