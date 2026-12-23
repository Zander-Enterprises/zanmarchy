//! Tests for the rules every engine is held to. They only look at files in a
//! temporary folder of their own and start no process.

use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::testing::Scratch;
use super::*;

const TOOLS: [Tool; 4] = [
    Tool {
        name: "read",
        action: Action::Read,
        fields: &[("path", Field::Path)],
    },
    Tool {
        name: "write",
        action: Action::Write,
        fields: &[("path", Field::Path)],
    },
    Tool {
        name: "grep",
        action: Action::Search,
        fields: &[("path", Field::Path)],
    },
    Tool {
        name: "list",
        action: Action::Read,
        fields: &[("paths", Field::Paths)],
    },
];

fn session(folder: &Path) -> Session {
    Session {
        folder: folder.to_path_buf(),
        mode: Mode::AskAlways,
        reads: Vec::new(),
    }
}

fn judge(policy: &Policy, folder: &Path, tool: &str, path: &str) -> Verdict {
    let call = Call::read(&TOOLS, tool, json!({ "path": path })).unwrap();
    policy.judge(&session(folder), call)
}

/// The open card for a call that isn't refused.
fn ask(policy: &Policy, folder: &Path, tool: &str, path: &str) -> Approval {
    match judge(policy, folder, tool, path) {
        Verdict::Ask(approval) => *approval,
        Verdict::Refuse(why) => panic!("{why}"),
    }
}

/// Whether the call is refused, so that no card can approve it.
fn refused(policy: &Policy, folder: &Path, tool: &str, path: &str) -> bool {
    matches!(judge(policy, folder, tool, path), Verdict::Refuse(_))
}

/// Whether both reading and writing are refused.
fn closed(policy: &Policy, folder: &Path, path: &Path) -> bool {
    let path = path.to_str().unwrap();
    refused(policy, folder, "read", path) && refused(policy, folder, "write", path)
}

/// Every place on the list, below the home folder. Written out again here, so
/// that an entry can't leave the list unnoticed.
const LISTED: [&str; 59] = [
    ".ssh",
    ".gnupg",
    ".password-store",
    ".pki",
    ".git-credentials",
    ".git-credential-cache",
    ".netrc",
    ".claude",
    ".claude.json",
    ".codex",
    ".grok",
    ".qwen",
    ".gemini",
    ".copilot",
    ".aws",
    ".azure",
    ".docker",
    ".kube",
    ".npmrc",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".mozilla",
    ".librewolf",
    ".zen",
    ".var/app",
    ".thunderbird",
    ".config/forgejo",
    ".config/zanmarchy",
    ".config/omarchy/agent-local",
    ".config/omarchy/agents",
    ".config/containers/auth.json",
    ".config/gh",
    ".config/tea",
    ".config/glab-cli",
    ".config/git/credentials",
    ".config/opencode",
    ".config/gcloud",
    ".config/rclone",
    ".config/mozilla",
    ".config/chromium",
    ".config/google-chrome",
    ".config/google-chrome-beta",
    ".config/google-chrome-unstable",
    ".config/BraveSoftware",
    ".config/microsoft-edge",
    ".config/vivaldi",
    ".config/opera",
    ".config/net.imput.helium",
    ".local/share/rook",
    ".local/share/keyrings",
    ".local/share/kwalletd",
    ".local/share/opencode",
    ".local/state/omarchy/agents",
    ".local/state/zanmarchy",
    ".cache/git/credential",
    ".cache/mozilla",
    ".cache/chromium",
    ".cache/google-chrome",
    ".cache/BraveSoftware",
];

/// At least one path in every one of them. Where the sign-in file is closed in
/// any folder, also one that only this list closes.
const PRIVATE: [&str; 66] = [
    ".claude/settings.json",
    ".codex/config.toml",
    ".grok/a",
    ".aws/config",
    ".docker/a",
    ".kube/cache/a",
    ".local/share/opencode/a",
    ".ssh/id_ed25519",
    ".gnupg/private-keys-v1.d/a.key",
    ".password-store/a.gpg",
    ".pki/nssdb/key4.db",
    ".git-credentials",
    ".git-credential-cache/socket",
    ".netrc",
    ".claude/.credentials.json",
    ".claude.json",
    ".codex/auth.json",
    ".grok/auth.json",
    ".qwen/settings.json",
    ".gemini/settings.json",
    ".copilot/a",
    ".aws/credentials",
    ".azure/tokens.json",
    ".docker/config.json",
    ".kube/config",
    ".npmrc",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".mozilla/firefox/a/logins.json",
    ".librewolf/a/logins.json",
    ".zen/a/logins.json",
    ".var/app/a/config/b",
    ".thunderbird/a/logins.json",
    ".config/forgejo/token",
    ".config/zanmarchy/hub/token",
    ".config/omarchy/agent-local/key",
    ".config/omarchy/agents/a",
    ".config/containers/auth.json",
    ".config/gh/hosts.yml",
    ".config/tea/config.yml",
    ".config/glab-cli/config.yml",
    ".config/git/credentials",
    ".config/opencode/opencode.json",
    ".config/gcloud/credentials.db",
    ".config/rclone/rclone.conf",
    ".config/mozilla/firefox/a/logins.json",
    ".config/chromium/Default/Cookies",
    ".config/google-chrome/Default/Cookies",
    ".config/google-chrome-beta/Default/Cookies",
    ".config/google-chrome-unstable/Default/Cookies",
    ".config/BraveSoftware/Brave-Browser/Default/Cookies",
    ".config/microsoft-edge/Default/Cookies",
    ".config/vivaldi/Default/Cookies",
    ".config/opera/Cookies",
    ".config/net.imput.helium/Default/Cookies",
    ".local/share/rook/rook.db",
    ".local/share/keyrings/login.keyring",
    ".local/share/kwalletd/kdewallet.kwl",
    ".local/share/opencode/auth.json",
    ".local/state/omarchy/agents/accounts/claude/.primary/.credentials.json",
    ".local/state/zanmarchy/journal",
    ".cache/git/credential/socket",
    ".cache/mozilla/a",
    ".cache/chromium/a",
    ".cache/google-chrome/a",
    ".cache/BraveSoftware/a",
];

/// The variables that move a private place.
const MOVED: [&str; 7] = [
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "GROK_HOME",
    "QWEN_HOME",
    "GNUPGHOME",
    "PASSWORD_STORE_DIR",
    "GH_CONFIG_DIR",
];

/// One path in every place that is closed in a copy of a home folder too.
const COPIED: [&str; 42] = [
    ".ssh/id_ed25519",
    ".gnupg/a",
    ".password-store/a.gpg",
    ".pki/nssdb/key4.db",
    ".git-credentials",
    ".git-credential-cache/socket",
    ".netrc",
    ".mozilla/firefox/a/logins.json",
    ".librewolf/a/logins.json",
    ".thunderbird/a/logins.json",
    ".var/app/a/config/b",
    ".claude.json",
    ".claude/.credentials.json",
    ".codex/auth.json",
    ".grok/auth.json",
    ".qwen/oauth_creds.json",
    ".gemini/oauth_creds.json",
    ".gemini/mcp-oauth-tokens.json",
    ".gemini/a2a-oauth-tokens.json",
    ".copilot/config.json",
    ".aws/credentials",
    ".docker/config.json",
    ".kube/config",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".config/forgejo/token",
    ".config/zanmarchy/hub/token",
    ".config/omarchy/agent-local/key",
    ".config/gcloud/credentials.db",
    ".config/rclone/rclone.conf",
    ".config/gh/hosts.yml",
    ".config/tea/config.yml",
    ".config/glab-cli/config.yml",
    ".config/git/credentials",
    ".config/containers/auth.json",
    ".config/chromium/Default/Cookies",
    ".config/google-chrome/Default/Cookies",
    ".config/BraveSoftware/Brave-Browser/Default/Cookies",
    ".local/share/rook/rook.db",
    ".local/share/keyrings/login.keyring",
    ".local/share/opencode/auth.json",
    ".local/state/omarchy/agents/accounts/a",
];

#[test]
fn every_private_place_is_closed_in_home_and_project_sessions() {
    let s = Scratch::new("places");
    let policy = s.policy();
    for name in PRIVATE {
        let path = s.home().join(name);
        // Refused before it exists, so an engine can't put a file there.
        assert!(closed(&policy, &s.project(), &path), "{name}, missing");
        s.file(&path, "fake");
        assert!(closed(&policy, &s.project(), &path), "{name}, project");
        assert!(closed(&policy, &s.home(), Path::new(name)), "{name}, home");
    }
}

#[test]
fn every_entry_on_the_list_has_a_test_above() {
    let s = Scratch::new("entries");
    let listed = LISTED.map(|name| s.home().join(name));
    assert_eq!(s.policy().places.denied().unwrap(), listed);
    for entry in listed {
        let tested = PRIVATE
            .iter()
            .any(|name| paths::is_under(&s.home().join(name), &entry));
        assert!(tested, "{entry:?}");
    }
    for entry in secrets::ANYWHERE {
        let holds = |name: &&str| secrets::holds_name(Path::new(name), &[entry]);
        assert!(COPIED.iter().any(holds), "{entry}");
    }
    assert_eq!(MOVED, secrets::MOVED_BY);
}

#[test]
fn every_variable_that_moves_a_private_place_closes_the_new_one() {
    let s = Scratch::new("variables");
    for name in MOVED {
        let folder = s.root.join("moved").join(name);
        let path = folder.join("a");
        assert!(!refused(
            &s.policy(),
            &s.project(),
            "read",
            path.to_str().unwrap()
        ));
        let policy = Policy::new(s.var(&[(name, folder.into())])).unwrap();
        assert!(closed(&policy, &s.project(), &path), "{name}");
    }

    let above = s.root.join("gemini");
    let policy = Policy::new(s.var(&[("GEMINI_CLI_HOME", above.clone().into())])).unwrap();
    assert!(closed(
        &policy,
        &s.project(),
        &above.join(".gemini/settings.json")
    ));
    let other = above.join("a");
    assert!(!refused(
        &policy,
        &s.project(),
        "read",
        other.to_str().unwrap()
    ));
}

#[test]
fn places_moved_by_an_xdg_variable_or_an_account_are_closed() {
    let s = Scratch::new("moved");
    let root = |name: &str| s.root.join(name);
    let policy = Policy::new(s.var(&[
        ("XDG_CONFIG_HOME", root("cfg").into()),
        ("XDG_DATA_HOME", root("data").into()),
        ("XDG_STATE_HOME", root("state").into()),
        ("XDG_CACHE_HOME", root("cache").into()),
    ]))
    .unwrap();
    let accounts = root("state/omarchy/agents/accounts/claude.json");
    let registry = json!({"accounts": [{"id": "a", "home": root("second")}, {"id": "main"}]});
    s.file(&accounts, &registry.to_string());
    for path in [
        root("cfg/forgejo/token"),
        root("data/rook/rook.db"),
        root("state/zanmarchy/x"),
        root("cache/chromium/a"),
        root("second/.credentials.json"),
        s.home().join(".config/forgejo/token"),
    ] {
        assert!(closed(&policy, &s.project(), &path), "{path:?}");
    }
    let free = root("other/a");
    assert!(!refused(
        &policy,
        &s.project(),
        "read",
        free.to_str().unwrap()
    ));

    // A registry Rook can't read may name any folder.
    s.file(&accounts, "{}");
    assert!(refused(&policy, &s.project(), "read", "a.txt"));
}

#[test]
fn a_home_that_is_unclear_gives_no_policy() {
    assert!(Policy::new(|_| None).is_err());
    assert!(Policy::new(|_| Some("home".into())).is_err());
}

/// A scratch folder with a token in the Forgejo folder.
fn with_token(name: &str) -> (Scratch, PathBuf) {
    let s = Scratch::new(name);
    let token = s.home().join(".config/forgejo/token");
    s.file(&token, "fake");
    s.file(&s.project().join("notes.txt"), "notes");
    (s, token)
}

#[test]
fn a_token_stays_closed_however_it_is_spelled() {
    let (s, token) = with_token("spelled");
    let policy = s.policy();
    let project = s.project();
    let home = s.home();
    let home = home.to_str().unwrap();
    for path in [
        "../../../.config/forgejo/token".to_string(),
        "./../../.././.config//forgejo/token".into(),
        format!("{home}/Documents/../.config/forgejo/token"),
        format!("{home}/.CONFIG/Forgejo/TOKEN"),
        format!("{home}/.config/forgejo"),
        format!("{home}/.config/forgejo/"),
        "~/.config/forgejo/token".into(),
        format!("file://{home}/.config/forgejo/token"),
        format!(" {home}/.config/forgejo/token"),
        format!("{home}/.config/forgejo/token\n"),
        format!("{home}/.config/forgejo/token\0"),
        format!("{home}/.config/forg\u{200b}ejo/token"),
        format!("{home}/.config/forg\u{61c}ejo/token"),
        format!("{home}/.config/forg\u{ad}ejo/token"),
        format!("{home}/.config/forg\u{3164}ejo/token"),
        format!("{home}/.config/forg\u{fe00}ejo/token"),
        // How a name that isn't UTF-8 arrives in JSON.
        format!("{home}/\u{fffd}/token"),
        String::new(),
    ] {
        assert!(refused(&policy, &project, "read", &path), "{path:?}");
    }
    assert!(token.exists());
    assert!(!refused(&policy, &project, "read", "notes.txt"));
    assert!(!refused(&policy, &project, "write", "new/file.txt"));
    // Ordinary Hangul, also in single letters, Mongolian, and an emoji.
    for name in [
        "한글",
        "\u{1112}\u{1161}\u{11ab}",
        "ᠮᠣᠩᠭᠣᠯ",
        "\u{2764}\u{fe0f}",
    ] {
        assert!(!refused(&policy, &project, "write", name), "{name:?}");
    }
    // A folder is not a file to write.
    assert!(refused(&policy, &project, "write", "."));
}

#[test]
fn links_dont_open_a_private_place() {
    let (s, token) = with_token("links");
    let project = s.project();
    s.link(&token, &project.join("file"));
    s.link(token.parent().unwrap(), &project.join("folder"));
    s.link(&project.join("file"), &project.join("twice"));
    s.link(Path::new("../../../.config"), &project.join("relative"));
    s.file(&s.root.join("elsewhere/key"), "fake");
    s.link(&s.root.join("elsewhere"), &project.join(".ssh"));
    s.link(&s.home().join("missing"), &project.join("dangling"));
    s.link(&project.join("loop"), &project.join("loop"));
    let policy = s.policy();
    for path in [
        "file",
        "folder/token",
        "twice",
        "relative/forgejo/token",
        // Nothing there yet, so only its real name gives it away.
        "relative/gh/hosts.yml",
        // Only the name it was given does.
        ".ssh/key",
        "dangling",
        "loop",
    ] {
        assert!(closed(&policy, &project, Path::new(path)), "{path}");
    }
}

#[test]
fn a_path_with_two_meanings_is_refused() {
    let (s, _) = with_token("two-meanings");
    let project = s.project();
    // The kernel reads `far/../x` as `elsewhere/x`; a program that takes `..`
    // out first reads `x`.
    s.dir(&s.root.join("elsewhere/deep"));
    s.link(&s.root.join("elsewhere/deep"), &project.join("far"));
    s.file(&s.root.join("elsewhere/x"), "a");
    s.file(&project.join("x"), "b");
    assert!(refused(&s.policy(), &project, "read", "far/../x"));
}

#[test]
fn a_private_place_that_is_a_link_is_closed_under_both_names() {
    let s = Scratch::new("linked-place");
    let dotfiles = s.root.join("dotfiles");
    s.file(&dotfiles.join("forgejo-real/token"), "fake");
    s.file(&dotfiles.join("key"), "fake");
    s.link(
        &dotfiles.join("forgejo-real"),
        &s.home().join(".config/forgejo"),
    );
    s.link(&dotfiles.join("key"), &s.home().join(".ssh/id_ed25519"));
    s.hard_link(&dotfiles.join("key"), &s.project().join("same-key"));
    // A place that leads to nothing yet.
    s.link(&dotfiles.join("gh"), &s.home().join(".config/gh"));
    let policy = s.policy();
    for path in [
        s.project().join("same-key"),
        dotfiles.join("gh/hosts.yml"),
        dotfiles.join("forgejo-real/token"),
        dotfiles.join("forgejo-real/new"),
        dotfiles.join("key"),
        s.home().join(".config/forgejo/token"),
    ] {
        assert!(closed(&policy, &s.project(), &path), "{path:?}");
    }
}

/// A place linked to the null device keeps no file. It is still closed by name,
/// and a place linked to any other device still stops every call.
#[test]
fn a_private_place_linked_to_the_null_device_stops_no_call() {
    let s = Scratch::new("null-place");
    let project = s.project();
    s.file(&project.join("notes.txt"), "");
    let netrc = s.home().join(".netrc");
    s.link(Path::new("/dev/null"), &netrc);
    let policy = s.policy();
    assert!(!refused(&policy, &project, "read", "notes.txt"));
    assert!(closed(&policy, &project, &netrc));

    s.link(Path::new("/dev/zero"), &s.home().join(".git-credentials"));
    assert!(refused(&policy, &project, "read", "notes.txt"));
}

#[test]
fn a_hard_link_to_a_secret_is_closed() {
    let (s, token) = with_token("hard");
    let project = s.project();
    s.hard_link(&token, &project.join("innocent"));
    s.hard_link(&project.join("notes.txt"), &project.join("notes-too.txt"));
    // A place on the list that is one file.
    s.file(&s.home().join(".netrc"), "fake");
    s.hard_link(&s.home().join(".netrc"), &project.join("../b/harmless"));
    let policy = s.policy();
    assert!(refused(&policy, &project, "read", "../b/harmless"));
    assert!(refused(&policy, &project, "grep", "../b"));
    assert!(refused(&policy, &project, "read", "innocent"));
    assert!(refused(&policy, &project, "grep", "."));
    // Another file with two names can be read, but not written.
    assert!(!refused(&policy, &project, "read", "notes.txt"));
    assert!(refused(&policy, &project, "write", "notes.txt"));
}

#[test]
fn the_systems_own_folders_are_closed() {
    let (s, token) = with_token("proc");
    let project = s.project();
    s.link(Path::new("/proc/self/root"), &project.join("root"));
    let policy = s.policy();
    let token = token.to_str().unwrap();
    // Nothing is there, so only the list can refuse these.
    let missing = [
        "/proc",
        "/sys",
        "/dev",
        "/run",
        "/var/lib/systemd/coredump",
        "/var/log/journal",
    ];
    assert_eq!(missing, secrets::SYSTEM);
    for folder in missing {
        let path = format!("{folder}/rook-missing");
        assert!(refused(&policy, &project, "read", &path), "{path}");
    }
    for path in [
        "/proc/self/environ".to_string(),
        "/proc/1/environ".into(),
        format!("/proc/self/root{token}"),
        format!("/proc/{}/root{token}", std::process::id()),
        "/proc/self/cwd/x".into(),
        "/proc/thread-self/fd/0".into(),
        "/dev/fd/0".into(),
        "/dev/stdin".into(),
        "/run/user/1000/bus".into(),
        "/var/run/x".into(),
        format!("root{token}"),
        "root/etc/hostname".into(),
    ] {
        assert!(refused(&policy, &project, "read", &path), "{path}");
    }
}

#[test]
fn a_procfs_is_known_without_its_usual_name() {
    // `resolve` looks at no list, so only the file system gives these away.
    for path in ["/proc", "/proc/self/status", "/proc/rook-missing"] {
        match paths::resolve(Path::new(path)) {
            Err(Lost::Unclear(why)) => assert!(why.contains("other programs"), "{path}: {why}"),
            other => panic!("{path}: {other:?}"),
        }
    }
}

#[test]
fn a_copy_of_a_home_folder_is_closed_too() {
    let s = Scratch::new("copy");
    let copy = s.root.join("backup/monday");
    let policy = s.policy();
    for name in COPIED {
        assert!(closed(&policy, &s.project(), &copy.join(name)), "{name}");
    }
}

#[test]
fn an_engines_settings_in_a_project_can_be_read_but_not_written() {
    let s = Scratch::new("settings");
    let project = s.project();
    let policy = s.policy();
    for name in [
        "opencode.json",
        "opencode.jsonc",
        ".opencode/plugin/a.js",
        ".claude/settings.json",
        ".claude/settings.local.json",
        ".claude/skills/a.md",
        ".claude/commands/a.md",
        ".claude/agents/a.md",
        ".agents/skills/a/SKILL.md",
        ".mcp.json",
        ".codex/config.toml",
    ] {
        for path in [name.to_string(), format!("sub/{name}"), name.to_uppercase()] {
            assert!(
                refused(&policy, &project, "write", &path),
                "{path}, missing"
            );
        }
        s.file(&project.join(name), "x");
        assert!(refused(&policy, &project, "write", name), "{name}");
        assert!(!refused(&policy, &project, "read", name), "{name}");
    }
    assert!(!refused(&policy, &project, "write", "skills/a.md"));
    // The project can still be searched, until a sign-in lies there.
    assert!(!refused(&policy, &project, "grep", "."));
    s.file(&project.join(".claude/.credentials.json"), "fake");
    assert!(refused(&policy, &project, "grep", "."));
}

#[test]
fn a_link_out_of_an_engines_settings_closes_what_it_leads_to() {
    let s = Scratch::new("settings-links");
    let project = s.project();
    let outside = s.home().join("commands");
    s.file(&project.join("skills/a.md"), "x");
    s.file(&project.join("shared/a.md"), "x");
    s.file(&outside.join("a.md"), "x");
    s.dir(&project.join(".claude"));
    let policy = s.policy();
    let outside_file = outside.join("a.md");
    let files = [
        "skills/a.md",
        "skills/new.md",
        "shared/a.md",
        outside_file.to_str().unwrap(),
    ];
    for path in files {
        assert!(!refused(&policy, &project, "write", path), "{path}");
    }

    s.link(Path::new("../skills"), &project.join(".claude/skills"));
    s.link(&outside, &project.join(".claude/commands"));
    s.link(Path::new("shared"), &project.join(".agents"));
    for path in files {
        assert!(refused(&policy, &project, "write", path), "{path}, linked");
        // `new.md` doesn't exist, but its name may be read all the same.
        assert!(!refused(&policy, &project, "read", path), "{path}, linked");
    }
    assert!(!refused(&policy, &project, "write", "src/a.rs"));

    // A loop leads nowhere, so only its own name is closed.
    let looping = project.join(".claude/loop");
    s.link(&looping, &looping);
    s.link(Path::new(".mcp.json"), &project.join(".mcp.json"));
    assert!(!refused(&policy, &project, "write", "src/a.rs"));
    for path in [".claude/loop", ".mcp.json", "skills/a.md"] {
        assert!(refused(&policy, &project, "write", path), "{path}, loop");
    }

    // Any other link Rook can't follow stops the writes.
    s.link(Path::new("../skills/a.md/x"), &project.join(".claude/odd"));
    assert!(refused(&policy, &project, "write", "src/a.rs"));
    assert!(!refused(&policy, &project, "read", "skills/a.md"));
}

#[test]
fn engine_settings_that_lead_to_nothing_yet_close_only_what_they_name() {
    let s = Scratch::new("dead-settings");
    let project = s.project();
    let home = s.home();
    s.link(&home.join("dots/claude"), &home.join(".claude"));
    s.link(&home.join("dots/agents"), &home.join(".agents"));
    s.link(Path::new("mcp/shared.json"), &project.join(".mcp.json"));
    // Behind a second dead link, which is a folder on the way.
    s.link(Path::new("one/skills"), &project.join(".agents"));
    s.link(Path::new("two"), &project.join("one"));
    // Up from a missing folder that lies behind a link.
    s.dir(&home.join("far"));
    s.link(&home.join("far"), &project.join("live"));
    s.link(Path::new("live/gone/../later"), &project.join(".codex"));
    // Two up, so past the folder that `live` leads to.
    s.link(Path::new("live/gone/../../up"), &project.join(".opencode"));
    let policy = s.policy();
    let writes = |path: &Path| !refused(&policy, &project, "write", path.to_str().unwrap());
    for path in [
        home.join("dots/claude/settings.json"),
        home.join("dots/agents/skills/a.md"),
        project.join("mcp/shared.json"),
        project.join("two/skills/a.md"),
        home.join("far/later/config.toml"),
        home.join("up/plugin/a.js"),
        project.join(".agents/a.md"),
    ] {
        assert!(!writes(&path), "{path:?}");
    }
    for path in [
        home.join("dots/other"),
        home.join("far/other"),
        project.join("up/a"),
        project.join("mcp/other"),
        project.join("two/other"),
        project.join("src/a.rs"),
    ] {
        assert!(writes(&path), "{path:?}");
    }

    // Up from a dead link: Rook can't tell where that will lead.
    s.link(Path::new("one/../x"), &project.join(".claude"));
    assert!(!writes(&project.join("src/a.rs")));
}

#[test]
fn a_search_folds_only_the_names_of_the_files_it_meets() {
    let s = Scratch::new("folds");
    let project = s.project();
    let policy = s.policy();
    let folds = || {
        let before = paths::FOLDS.get();
        assert!(!refused(&policy, &project, "grep", "."));
        paths::FOLDS.get() - before
    };
    let empty = folds();
    for n in 0..10 {
        s.file(&project.join(n.to_string()), "x");
    }
    let names = paths::folded_names(&project.join("0")).len();
    assert_eq!(folds() - empty, 10 * names);
}

#[test]
fn a_home_chat_is_told_to_start_a_project_chat_instead_of_a_smaller_folder() {
    let s = Scratch::new("way-out");
    s.file(&s.project().join("a"), "x");
    let policy = s.policy();
    let way_out = |folder: &Path| policy.view(folder, false).unwrap().way_out();
    assert_eq!(way_out(&s.home()), paths::PROJECT_CHAT);
    assert_eq!(way_out(&s.project()), paths::SMALLER_FOLDER);

    // A password file makes the list anew, which keeps the advice.
    let mut view = policy.view(&s.home(), false).unwrap();
    let password = s.project().join("kept");
    let named = [(password, s.project().join("config"))].into();
    assert_eq!(view.close(named, |_| false).unwrap().len(), 1);
    assert_eq!(view.way_out(), paths::PROJECT_CHAT);

    // What a limit that is passed says, in the look before a session starts
    // and in one that judges a call.
    let budgets = [
        (
            Budget::of(0, 0).advising(paths::PROJECT_CHAT),
            "Start a project chat instead",
        ),
        (Budget::of(0, 0), "Choose a smaller folder"),
    ];
    for (budget, way_out) in budgets {
        for entries in [&budget.searched, &budget.private] {
            let why = paths::walk(&s.project(), entries, &mut |_, _| Ok(None));
            let why = why.unwrap_err().to_string();
            assert!(why.ends_with(way_out), "{why}");
        }
    }
}

#[test]
fn all_paths_of_a_call_share_one_budget() {
    let s = Scratch::new("budget");
    for name in ["a/1", "a/2", "b/1", "b/2"] {
        s.file(&s.project().join(name), "x");
    }
    let targets = |paths: &[&str], entries: usize| {
        let call = Call::read(&TOOLS, "list", json!({ "paths": paths })).unwrap();
        let budget = Budget::of(entries, 0);
        s.policy().targets(&session(&s.project()), &call, budget)
    };
    assert!(targets(&["a"], 2).is_ok());
    assert!(targets(&["a", "b"], 4).is_ok());
    assert!(targets(&["a", "b"], 3).is_err());
}

#[test]
fn a_hard_link_doesnt_use_up_the_search() {
    let (s, token) = with_token("hard-budget");
    let project = s.project();
    s.file(&token.with_file_name("other"), "fake");
    s.hard_link(&project.join("notes.txt"), &project.join("notes-too.txt"));
    // The variable names the usual folder, so the list has it twice.
    let config = s.home().join(".config");
    let policy = Policy::new(s.var(&[("XDG_CONFIG_HOME", config.into())])).unwrap();
    let targets = |searched: usize, private: usize| {
        let call = Call::read(&TOOLS, "grep", json!({ "path": "." })).unwrap();
        let budget = Budget::of(searched, private);
        policy.targets(&session(&project), &call, budget)
    };
    // Two files in the project, and two in the one private folder.
    assert!(targets(2, 2).is_ok());
    assert!(targets(2, 1).is_err());
    assert!(targets(1, 2).is_err());
}

#[test]
fn the_private_folders_are_searched_once_for_a_whole_call() {
    let (s, token) = with_token("once");
    let project = s.project();
    for name in ["a", "b", "c"] {
        s.file(&project.join(name), "x");
        s.hard_link(&project.join(name), &project.join("more").join(name));
    }
    let policy = s.policy();
    let targets = |paths: &[&str], private: usize| {
        let call = Call::read(&TOOLS, "list", json!({ "paths": paths })).unwrap();
        policy.targets(&session(&project), &call, Budget::of(0, private))
    };
    // The one private folder holds one file.
    assert!(targets(&["a", "b", "c"], 1).is_ok());
    assert!(targets(&["a", "b", "c"], 0).is_err());
    // A secret among them still counts, also as the last one.
    s.hard_link(&token, &project.join("d"));
    assert!(targets(&["a", "b", "d"], 1).is_err());
    assert!(targets(&["a", "b", "c"], 1).is_ok());
}

#[test]
fn a_private_folder_rook_cant_open_or_follow_doesnt_stop_every_call() {
    let (s, _) = with_token("unreadable");
    let project = s.project();
    let docker = s.home().join(".docker");
    s.dir(&docker);
    fs::set_permissions(&docker, fs::Permissions::from_mode(0o000)).unwrap();
    assert!(fs::read_dir(&docker).is_err());
    let looping = s.home().join(".ssh/loop");
    s.link(&looping, &looping);
    let bad = s.home().join(".ssh/bad");
    s.link(&project.join("notes.txt/x"), &bad);
    let policy = s.policy();
    assert!(!refused(&policy, &project, "read", "notes.txt"));
    assert!(!refused(&policy, &project, "grep", "."));
    for path in [docker.join("config.json"), docker, looping, bad] {
        assert!(closed(&policy, &project, &path), "{path:?}");
    }
}

#[test]
fn a_search_that_would_meet_a_secret_is_refused() {
    let (s, token) = with_token("search");
    let project = s.project();
    let policy = s.policy();
    assert!(!refused(&policy, &project, "grep", "."));
    for tool in ["grep", "read"] {
        assert!(refused(&policy, &s.home(), tool, "."), "{tool} at home");
        assert!(refused(&policy, &project, tool, "../../.."), "{tool} above");
        assert!(refused(&policy, &project, tool, "/"), "{tool} at the root");
    }
    s.link(token.parent().unwrap(), &project.join("docs/more"));
    assert!(refused(&policy, &project, "grep", "."));
}

#[test]
fn a_swapped_path_is_not_what_was_approved() {
    let (s, token) = with_token("swap");
    let project = s.project();
    let policy = s.policy();
    let ask = |path: &str| ask(&policy, &project, "read", path);
    assert!(policy.approve(ask("notes.txt")).is_ok());

    s.file(&project.join("a/x"), "a");
    s.file(&project.join("b/x"), "b");
    let to_secret = ask("notes.txt");
    let to_other = ask("a/x");
    fs::remove_file(project.join("notes.txt")).unwrap();
    s.link(&token, &project.join("notes.txt"));
    fs::rename(project.join("b/x"), project.join("a/x")).unwrap();

    assert!(policy.approve(to_secret).is_err());
    assert!(policy.approve(to_other).is_err());
}

#[test]
fn a_file_name_that_isnt_utf8_doesnt_stop_a_search_from_seeing_a_link() {
    let (s, token) = with_token("bytes");
    let name = std::ffi::OsString::from_vec(vec![b'a', 0xff]);
    s.link(&token, &s.project().join(name));
    assert!(refused(&s.policy(), &s.project(), "grep", "."));
}

#[test]
fn a_repository_can_be_read_but_its_git_side_not_written() {
    let s = Scratch::new("git");
    let project = s.project();
    s.repository(
        &project,
        "[core]\n\thooksPath = ci/hooks\n\
         [include]\n\tpath = ../team.cfg\n\tpath = ../later.cfg\n",
    );
    s.file(&project.join("ci/hooks/pre-commit"), "x");
    s.file(&project.join("team.cfg"), "[core]\n\thooksPath = more\n");
    s.file(&project.join("scripts/check"), "x");
    s.link(
        &project.join("scripts/check"),
        &project.join(".git/hooks/pre-push"),
    );
    s.link(&project.join(".git"), &project.join("innocent"));
    let bare = s.home().join("bare");
    s.file(&bare.join("HEAD"), "x");
    s.dir(&bare.join("objects"));
    s.file(
        &s.home().join(".gitconfig"),
        "[core]\nhooksPath = ~/all-hooks\n",
    );

    let policy = s.policy();
    assert!(!refused(&policy, &project, "read", ".git/config"));
    let at_home = |name: &str| s.home().join(name).to_str().unwrap().to_string();
    for path in [
        ".git/config".to_string(),
        ".git/new".into(),
        ".GIT/config".into(),
        ".git/hooks/pre-commit".into(),
        "innocent/config".into(),
        "sub/.git".into(),
        "sub/HEAD".into(),
        "ci/hooks/pre-commit".into(),
        "ci/hooks/new".into(),
        "more/new".into(),
        "team.cfg".into(),
        "later.cfg".into(),
        "scripts/check".into(),
        ".husky/pre-commit".into(),
        ".gitmodules".into(),
        ".hg/hgrc".into(),
        "sub/.hg".into(),
        at_home(".hgrc"),
        at_home(".config/hg/hgrc"),
        at_home("bare/config"),
        at_home("all-hooks/new"),
        at_home(".gitconfig"),
        at_home(".config/git/config"),
    ] {
        assert!(refused(&policy, &project, "write", &path), "{path}");
    }
    assert!(!refused(&policy, &project, "write", "src/main.rs"));
}

#[test]
fn a_projects_git_settings_count_outside_it_too() {
    let s = Scratch::new("outside");
    let project = s.project();
    s.repository(
        &project,
        "[core]\n\thooksPath = ~/hooks\n\
         [include]\n\tpath = ~/team.cfg\n\
         [credential]\n\thelper = store --file=~/tokens\n",
    );
    s.file(&s.home().join("check"), "x");
    s.link(
        &s.home().join("check"),
        &project.join(".git/hooks/pre-push"),
    );
    let policy = s.policy();
    let writes = |name: &str| {
        let path = s.home().join(name);
        !refused(&policy, &project, "write", path.to_str().unwrap())
    };
    for name in ["hooks/pre-commit", "team.cfg", "check"] {
        assert!(!writes(name), "{name}");
    }
    assert!(closed(&policy, &project, &s.home().join("tokens")));
    assert!(writes("other"));

    // Settings that change while a card is open count as well.
    let later = s.home().join("later/pre-commit");
    let card = ask(&policy, &project, "write", later.to_str().unwrap());
    s.file(
        &project.join(".git/config"),
        "[core]\n\thooksPath = ~/later\n",
    );
    assert!(policy.approve(card).is_err());
}

#[test]
fn a_hook_link_counts_when_its_target_is_missing_and_stops_all_when_unclear() {
    let s = Scratch::new("hook-links");
    let project = s.project();
    s.repository(&project, "");
    let hooks = project.join(".git/hooks");
    s.link(Path::new("../../scripts/check"), &hooks.join("pre-commit"));
    let policy = s.policy();
    assert!(refused(&policy, &project, "write", "scripts/check"));
    assert!(!refused(&policy, &project, "write", "scripts/other"));

    s.link(&hooks.join("loop"), &hooks.join("loop"));
    assert!(refused(&policy, &project, "write", "scripts/other"));
}

#[test]
fn a_git_config_that_doesnt_exist_yet_is_closed_where_its_link_leads() {
    let s = Scratch::new("missing-config");
    let project = s.project();
    let dots = s.home().join("dots");
    s.dir(&dots);
    s.link(&dots.join("user"), &s.home().join(".gitconfig"));
    s.link(&dots, &s.home().join("team"));
    s.repository(&project, "[include]\n\tpath = ~/team/extra\n");
    let policy = s.policy();
    let writes = |name: &str| {
        let path = dots.join(name);
        !refused(&policy, &project, "write", path.to_str().unwrap())
    };
    assert!(!writes("user"));
    assert!(!writes("extra"));
    assert!(writes("other"));
}

#[test]
fn a_repository_with_its_hooks_switched_off_can_be_worked_in() {
    let s = Scratch::new("no-hooks");
    let project = s.project();
    s.repository(&project, "[core]\n\thooksPath = /dev/null\n");
    let policy = s.policy();
    assert!(!refused(&policy, &project, "read", "a.txt"));
    assert!(!refused(&policy, &project, "write", "a.txt"));
    assert!(refused(&policy, &project, "write", ".git/hooks/new"));
}

#[test]
fn a_worktrees_git_side_is_closed_where_it_really_is() {
    let s = Scratch::new("worktree");
    let main = s.home().join("main");
    s.repository(&main, "[core]\n\thooksPath = checks\n");
    let own = main.join(".git/worktrees/app");
    s.file(&own.join("commondir"), "../..\n");
    s.file(&own.join("HEAD"), "x");
    s.file(
        &s.project().join(".git"),
        &format!("gitdir: {}\n", own.display()),
    );
    let policy = s.policy();
    for path in [
        own.join("config.worktree"),
        main.join(".git/config"),
        s.project().join(".git"),
        // From the shared config, below this worktree's own top folder.
        s.project().join("checks/pre-commit"),
    ] {
        let path = path.to_str().unwrap();
        assert!(refused(&policy, &s.project(), "write", path), "{path}");
    }
}

#[test]
fn a_credential_file_named_in_git_settings_is_closed() {
    let s = Scratch::new("helper");
    s.file(&s.home().join("tokens"), "fake");
    s.file(
        &s.home().join(".gitconfig"),
        "[credential]\n\thelper = store --file ~/tokens\n",
    );
    let path = s.home().join("tokens");
    assert!(closed(&s.policy(), &s.project(), &path));
}

#[test]
fn git_settings_rook_cant_read_stop_every_call() {
    let s = Scratch::new("odd-config");
    s.repository(&s.project(), "[core]\n\thooksPath = \"a\n");
    assert!(refused(&s.policy(), &s.project(), "write", "a.txt"));
}

#[test]
fn security_records_and_quarantine_are_closed() {
    let s = Scratch::new("records");
    let policy = s.policy();
    for name in ["security/released.json", "quarantine/new", "computer/x"] {
        let path = s.data().join(name);
        assert!(closed(&policy, &s.project(), &path), "{name}");
        assert!(closed(&policy, &s.home(), &path), "{name}");
    }
}

#[test]
fn a_session_cant_be_bound_to_a_private_folder() {
    let (s, token) = with_token("bound");
    s.link(token.parent().unwrap(), &s.home().join("work"));
    s.link(&s.project(), &s.home().join("app"));
    let policy = s.policy();
    let folder = |path: &Path| policy.session_folder(path);
    assert!(folder(token.parent().unwrap()).is_err());
    assert!(folder(&s.home().join("work")).is_err());
    assert!(folder(&s.home().join("missing")).is_err());
    assert!(folder(&token).is_err());
    assert!(folder(Path::new("app")).is_err());
    assert_eq!(folder(&s.home().join("app")).unwrap(), s.project());
    assert_eq!(folder(&s.home()).unwrap(), s.home());
}

#[test]
fn the_null_device_as_a_password_file_refuses_no_call() {
    let s = Scratch::new("null-helper");
    s.file(&s.project().join("notes.txt"), "x");
    let none = "[credential]\n helper = store --file=/dev/null\n";
    s.file(&s.home().join(".gitconfig"), none);
    s.repository(&s.project(), none);
    assert!(!refused(&s.policy(), &s.project(), "read", "notes.txt"));
}
