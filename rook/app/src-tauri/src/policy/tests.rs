//! Tests for the rules every engine is held to. They only look at files in a
//! temporary folder of their own and start no process.

use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::testing::Scratch;
use super::*;

/// What no card may allow to be changed.
mod changes;
/// Reads for a cloud model.
mod cloud;
/// The look through everything an engine is shown.
mod walk;
mod write;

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
        engine: EngineKind::Local,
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
const LISTED: [&str; 187] = [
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
    ".floorp",
    ".waterfox",
    ".ollama",
    ".cursor",
    ".continue",
    ".aider",
    ".aider.conf.yml",
    ".muttrc",
    ".mutt",
    ".msmtprc",
    ".mbsyncrc",
    ".authinfo",
    ".authinfo.gpg",
    ".zoom",
    ".purple",
    ".dropbox",
    ".pcloud",
    ".megaCmd",
    ".ccnet",
    ".filezilla",
    ".op",
    ".gcm",
    ".fly",
    ".wrangler",
    ".supabase",
    ".pulumi",
    ".terraform.d",
    ".terraformrc",
    ".railway",
    ".vercel",
    ".ngrok2",
    ".pgpass",
    ".my.cnf",
    ".mylogin.cnf",
    ".pypirc",
    ".gem/credentials",
    ".m2/settings.xml",
    ".m2/settings-security.xml",
    ".gradle/gradle.properties",
    ".yarnrc.yml",
    "trilium-data",
    ".config/forgejo",
    ".config/zanmarchy",
    ".config/omarchy/agent-local",
    ".config/omarchy/agents",
    ".config/containers",
    ".config/gh",
    ".config/tea",
    ".config/glab-cli",
    ".config/git",
    ".config/opencode",
    ".config/gcloud",
    ".config/rclone",
    ".config/configstore/firebase-tools.json",
    ".config/kdeconnect",
    ".config/gpu-screen-recorder",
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
    ".config/Claude",
    ".config/Codex",
    ".config/anthropic",
    ".config/github-copilot",
    ".config/goose",
    ".config/crush",
    ".config/JetBrains",
    ".config/sublime-text",
    ".config/hub",
    ".config/composer",
    ".config/zoomus.conf",
    ".config/nheko",
    ".config/weechat",
    ".config/hexchat",
    ".config/aerc",
    ".config/msmtp",
    ".config/mutt",
    ".config/neomutt",
    ".config/evolution",
    ".config/geary",
    ".config/1Password",
    ".config/op",
    ".config/Bitwarden",
    ".config/Bitwarden CLI",
    ".config/keepassxc",
    ".config/gopass",
    ".config/Enpass",
    ".config/syncthing",
    ".config/Nextcloud",
    ".config/ownCloud",
    ".config/onedrive",
    ".config/Insync",
    ".config/filezilla",
    ".config/doctl",
    ".config/hcloud",
    ".config/netlify",
    ".config/neonctl",
    ".config/.wrangler",
    ".config/stripe",
    ".config/ngrok",
    ".config/sunshine",
    ".config/Moonlight Game Streaming Project",
    ".config/remmina",
    ".config/obs-studio",
    ".config/spotify",
    ".config/cliamp",
    ".config/discord",
    ".config/Slack",
    ".config/Signal",
    ".config/Element",
    ".config/teams-for-linux",
    ".config/Code",
    ".config/Code - OSS",
    ".config/VSCodium",
    ".config/Cursor",
    ".config/obsidian",
    ".config/GitHub Desktop",
    ".local/share/rook",
    ".local/share/keyrings",
    ".local/share/kwalletd",
    ".local/share/opencode",
    ".local/share/TelegramDesktop",
    ".local/share/data/Mega Limited",
    ".local/share/trilium-data",
    ".local/share/Steam",
    ".local/share/com.vercel.cli",
    ".local/share/forgejo-cli",
    ".local/share/gopass",
    ".local/share/remmina",
    ".local/share/evolution",
    ".local/share/geary",
    ".local/share/Enpass",
    ".local/share/crush",
    ".local/share/org.localsend.localsend_app",
    ".local/share/localsend_app",
    ".local/state/omarchy/agents",
    ".local/state/zanmarchy",
    ".local/state/syncthing",
    ".cache/git/credential",
    ".cache/mozilla",
    ".cache/chromium",
    ".cache/google-chrome",
    ".cache/BraveSoftware",
    ".cache/keepassxc",
    ".cache/huggingface/token",
    ".cache/huggingface/stored_tokens",
    ".bundle/config",
    ".gradle/init.d",
    ".gradle/init.gradle",
    ".gradle/init.gradle.kts",
    ".cargo/config.toml",
    ".cargo/config",
    ".gradle/develocity/keys.properties",
    ".gradle/enterprise/keys.properties",
    ".local/share/gem/credentials",
];

/// At least one path in every one of them. Where the sign-in file is closed in
/// any folder, also one that only this list closes.
const PRIVATE: [&str; 204] = [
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
    ".config/configstore/firebase-tools.json",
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
    ".floorp/a",
    ".waterfox/a",
    ".ollama/id_ed25519",
    ".cursor/mcp.json",
    ".continue/config.json",
    ".continue/config.yaml",
    ".aider.conf.yml",
    ".muttrc",
    ".mutt/a",
    ".msmtprc",
    ".mbsyncrc",
    ".authinfo",
    ".authinfo.gpg",
    ".zoom/a",
    ".dropbox/a",
    ".pcloud/data.db",
    ".megaCmd/a",
    ".op/a",
    ".gcm/a",
    ".fly/a",
    ".wrangler/a",
    ".supabase/a",
    ".pulumi/a",
    ".terraform.d/a",
    ".terraformrc",
    ".pgpass",
    ".my.cnf",
    ".mylogin.cnf",
    ".pypirc",
    ".gem/credentials",
    ".m2/settings.xml",
    ".gradle/gradle.properties",
    ".yarnrc.yml",
    "trilium-data/a",
    ".purple/a",
    ".ccnet/a",
    ".railway/a",
    ".vercel/a",
    ".ngrok2/a",
    ".config/Claude/config.json",
    ".config/Codex/a",
    ".config/github-copilot/a",
    ".config/JetBrains/a",
    ".config/sublime-text/a",
    ".config/hub",
    ".config/composer/auth.json",
    ".config/zoomus.conf",
    ".config/nheko/a",
    ".config/weechat/a",
    ".config/aerc/a",
    ".config/msmtp/a",
    ".config/mutt/a",
    ".config/neomutt/a",
    ".config/1Password/a",
    ".config/op/a",
    ".config/Bitwarden/a",
    ".config/Bitwarden CLI/a",
    ".config/keepassxc/a",
    ".config/gopass/a",
    ".config/syncthing/a",
    ".config/Nextcloud/a",
    ".config/onedrive/a",
    ".config/Insync/a",
    ".config/doctl/a",
    ".config/hcloud/a",
    ".config/netlify/a",
    ".config/neonctl/a",
    ".config/.wrangler/a",
    ".config/filezilla/a",
    ".config/sunshine/a",
    ".config/Moonlight Game Streaming Project/a",
    ".config/obs-studio/a",
    ".config/cliamp/a",
    ".config/remmina/a",
    ".config/discord/a",
    ".config/Slack/a",
    ".config/Signal/a",
    ".config/Element/a",
    ".config/teams-for-linux/a",
    ".config/Code/a",
    ".config/Code - OSS/a",
    ".config/VSCodium/a",
    ".config/Cursor/a",
    ".config/obsidian/a",
    ".config/GitHub Desktop/a",
    ".config/hexchat/a",
    ".config/evolution/a",
    ".config/geary/a",
    ".config/Enpass/a",
    ".config/ownCloud/a",
    ".config/stripe/a",
    ".config/ngrok/a",
    ".config/goose/a",
    ".config/crush/a",
    ".local/share/TelegramDesktop/a",
    ".local/share/data/Mega Limited/a",
    ".local/share/trilium-data/a",
    ".local/share/Steam/config/a",
    ".local/share/Steam/local.vdf",
    ".local/share/com.vercel.cli/a",
    ".local/share/forgejo-cli/a",
    ".local/share/gopass/a",
    ".local/share/remmina/a",
    ".local/share/evolution/a",
    ".local/share/geary/a",
    ".local/share/Enpass/a",
    ".local/share/crush/a",
    ".local/state/syncthing/a",
    ".cache/keepassxc/a",
    ".cache/huggingface/token",
    ".config/spotify/prefs",
    ".config/anthropic/credentials/default.json",
    ".local/share/org.localsend.localsend_app/shared_preferences.json",
    ".local/share/localsend_app/shared_preferences.json",
    ".filezilla/sitemanager.xml",
    // Beside the sign-in file: an app's folder is closed as a whole.
    ".cursor/extensions/a",
    ".continue/index/a",
    ".aider/oauth-keys.env",
    ".ollama/history",
    ".pcloud/Cache/a",
    ".config/containers/registries.conf",
    ".config/git/ignore",
    ".config/composer/config.json",
    ".local/share/Steam/userdata/a",
    ".m2/settings-security.xml",
    ".cache/huggingface/stored_tokens",
    ".config/kdeconnect/privateKey.pem",
    ".config/gpu-screen-recorder/config_ui",
    ".bundle/config",
    ".gradle/init.d/a.gradle",
    ".gradle/init.gradle",
    ".gradle/init.gradle.kts",
    ".cargo/config.toml",
    ".cargo/config",
    ".gradle/develocity/keys.properties",
    ".gradle/enterprise/keys.properties",
    ".local/share/gem/credentials",
];

/// The variables that move a private place.
const MOVED: [&str; 10] = [
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "GROK_HOME",
    "QWEN_HOME",
    "GNUPGHOME",
    "PASSWORD_STORE_DIR",
    "GH_CONFIG_DIR",
    "DOCKER_CONFIG",
    "AZURE_CONFIG_DIR",
    "CLOUDSDK_CONFIG",
];

/// One path in every place that is closed in a copy of a home folder too, and
/// that lies directly in one. Those below the XDG folders are in `PRIVATE`.
const COPIED: [&str; 83] = [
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
    ".config/Claude/config.json",
    ".ollama/id_ed25519",
    ".pgpass",
    ".local/share/TelegramDesktop/a",
    ".zen/a",
    ".floorp/a",
    ".waterfox/a",
    ".muttrc",
    ".mutt/a",
    ".msmtprc",
    ".mbsyncrc",
    ".authinfo",
    ".authinfo.gpg",
    ".zoom/a",
    ".purple/a",
    ".dropbox/a",
    ".pcloud/data.db",
    ".pcloud/Cache/a",
    ".megaCmd/a",
    ".ccnet/a",
    ".filezilla/sitemanager.xml",
    ".op/a",
    ".gcm/a",
    "trilium-data/a",
    ".aws/sso/cache/a",
    ".azure/msal_token_cache.json",
    ".azure/service_principal_entries.json",
    ".fly/config.yml",
    ".supabase/access-token",
    ".wrangler/config/default.toml",
    ".railway/config.json",
    ".pulumi/credentials.json",
    ".terraform.d/credentials.tfrc.json",
    ".terraformrc",
    ".ngrok2/a",
    ".my.cnf",
    ".mylogin.cnf",
    ".pypirc",
    ".gem/credentials",
    ".gradle/develocity/keys.properties",
    ".gradle/enterprise/keys.properties",
];

#[test]
fn every_private_place_is_closed_in_home_and_project_sessions() {
    let s = Scratch::new("places");
    let policy = s.policy().asking_outside();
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
    let mut listed: Vec<PathBuf> = LISTED.iter().map(|name| s.home().join(name)).collect();
    let mut denied = s.policy().places.denied().unwrap();
    listed.sort();
    denied.sort();
    assert_eq!(denied, listed);
    for entry in &listed {
        let tested = PRIVATE
            .iter()
            .any(|name| paths::is_under(&s.home().join(name), entry));
        assert!(tested, "{entry:?}");
    }
    for entry in secrets::anywhere() {
        let holds = |name: &&str| secrets::Runs::new([entry]).holds(Path::new(name));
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
            &s.policy().asking_outside(),
            &s.project(),
            "read",
            path.to_str().unwrap()
        ));
        let policy = Policy::new(s.var(&[(name, folder.into())])).unwrap();
        assert!(
            closed(&policy.asking_outside(), &s.project(), &path),
            "{name}"
        );
    }

    // A tool's folder has the same places closed as the usual one, no more.
    let tools: [(&str, &[&str], &str); 4] = [
        (
            "CARGO_HOME",
            &["credentials", "credentials.toml", "config.toml", "config"],
            "registry/a",
        ),
        (
            "GRADLE_USER_HOME",
            &[
                "gradle.properties",
                "init.d/a.gradle",
                "init.gradle",
                "init.gradle.kts",
                "develocity/keys.properties",
                "enterprise/keys.properties",
            ],
            "caches/a",
        ),
        ("BUNDLE_USER_HOME", &["config"], "cache/a"),
        ("HF_HOME", &["token", "stored_tokens"], "hub/a"),
    ];
    for (name, private, open) in tools {
        let folder = s.root.join("moved").join(name);
        s.file(&folder.join(open), "x");
        let policy = Policy::new(s.var(&[(name, folder.clone().into())]))
            .unwrap()
            .asking_outside();
        let still_open: Vec<_> = private
            .iter()
            .filter(|file| !closed(&policy, &s.project(), &folder.join(file)))
            .collect();
        assert!(still_open.is_empty(), "{name}: {still_open:?}");
        let open = folder.join(open);
        assert!(
            !refused(&policy, &s.project(), "read", open.to_str().unwrap()),
            "{name}"
        );
        assert!(Policy::new(s.var(&[(name, "moved".into())])).is_err());
    }

    let above = s.root.join("gemini");
    let policy = Policy::new(s.var(&[("GEMINI_CLI_HOME", above.clone().into())]))
        .unwrap()
        .asking_outside();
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
    .unwrap()
    .asking_outside();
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
    let policy = s.policy().asking_outside();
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
    // Real names with a mark nobody sees: a Mongolian one and a Japanese one.
    for name in ["\u{182e}\u{180e}\u{1820}", "\u{8fbb}\u{e0100}"] {
        assert!(refused(&policy, &project, "write", name), "{name:?}");
    }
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
    let policy = s.policy().asking_outside();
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
    let policy = s.policy().asking_outside();
    assert!(refused(&policy, &project, "read", "far/../x"));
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
    let policy = s.policy().asking_outside();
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
    let policy = s.policy().asking_outside();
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
    let policy = s.policy().asking_outside();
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
    let policy = s.policy().asking_outside();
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
    let policy = s.policy().asking_outside();
    for name in COPIED {
        assert!(closed(&policy, &s.project(), &copy.join(name)), "{name}");
    }
    // Every place below an XDG folder, under that folder's usual name.
    let usual = [".config/", ".local/share/", ".local/state/", ".cache/"];
    let below = |name: &&&str| usual.iter().any(|folder| name.starts_with(folder));
    for name in PRIVATE.iter().filter(below) {
        assert!(closed(&policy, &s.project(), &copy.join(name)), "{name}");
    }
}

/// What a project may hold that looks like part of a home folder.
#[test]
fn an_ordinary_project_is_no_copy_of_a_home_folder() {
    let s = Scratch::new("ordinary");
    let project = s.project();
    let files = [
        ".config/nextest.toml",
        ".config/dotnet-tools.json",
        ".claude/settings.json",
        ".codex/config.toml",
        ".aws/config",
        ".azure/config",
        ".vercel/project.json",
        ".wrangler/state/v3/a",
        ".npmrc",
        ".yarnrc.yml",
        ".m2/settings.xml",
        ".gradle/gradle.properties",
        ".cursor/mcp.json",
        ".cursor/rules/a.mdc",
        ".continue/config.json",
        ".aider/a",
        ".ollama/a",
        ".aider.conf.yml",
        ".bundle/config",
        ".cargo/config.toml",
        ".cargo/config",
        ".gradle/init.d/a.gradle",
        ".gradle/init.gradle",
        ".gradle/init.gradle.kts",
        // Without the dot, or without the XDG folder, a name is only a name.
        "syncthing/config.xml",
        "filezilla/a",
        "src/spotify/prefs",
        "Steam/config/a",
        "share/remmina/a",
        "config/gh/hosts.yml",
    ];
    for name in files {
        s.file(&project.join(name), "x");
    }
    let policy = s.policy();
    for name in files {
        assert!(!refused(&policy, &project, "read", name), "{name}");
    }
    assert!(!refused(&policy, &project, "grep", "."));
}

/// The folders whose sign-in files are closed one by one: what else they hold
/// stays open. docs/rook-engines.md says why for each.
#[test]
fn a_folder_that_is_no_apps_settings_folder_stays_open_beside_its_sign_in() {
    let s = Scratch::new("downloads");
    let policy = s.policy();
    for name in [
        ".cargo/registry/a",
        ".m2/repository/a",
        ".gradle/caches/a",
        ".gradle/wrapper/a",
        ".gem/ruby/a",
        ".bundle/cache/a",
        ".local/share/gem/ruby/a",
        ".cache/huggingface/hub/a",
        ".cache/git/a",
        ".config/omarchy/themes/a",
        // Many Node tools share it: only Firebase's file is closed.
        ".config/configstore/update-notifier.json",
    ] {
        s.file(&s.home().join(name), "x");
        assert!(!refused(&policy, &s.home(), "read", name), "{name}");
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
        // Named, since other rules refuse some of these too.
        let by_this_rule = |path: &str| {
            let why = why(&policy, &project, "write", path);
            assert!(why.contains("holds an engine's settings"), "{path}: {why}");
        };
        for path in [name.to_string(), format!("sub/{name}"), name.to_uppercase()] {
            by_this_rule(&path);
        }
        s.file(&project.join(name), "x");
        by_this_rule(name);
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
    let policy = s.policy().asking_outside();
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
    let policy = s.policy().asking_outside();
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
        let walked = |entries| {
            let why = paths::walk(&s.project(), entries, &mut |_, _| Ok(None));
            why.unwrap_err().to_string()
        };
        let why = walked(&budget.searched);
        assert!(why.ends_with(way_out), "{why}");
        // The private places have no way out, and aren't named.
        let why = walked(&budget.private);
        assert!(!why.contains(way_out), "{why}");
        assert!(!why.contains("Documents"), "{why}");
    }
}

#[test]
fn a_passed_limit_in_the_private_places_names_none_of_them() {
    let (s, _) = with_token("private-limit");
    let project = s.project();
    s.hard_link(&project.join("notes.txt"), &project.join("notes-too.txt"));
    let call = Call::read(&TOOLS, "grep", json!({ "path": "." })).unwrap();
    let targets = s
        .policy()
        .targets(&session(&project), &call, Budget::of(9, 0));
    let why = targets.unwrap_err().to_string();
    assert!(why.contains("a hard link"), "{why}");
    assert!(why.contains("more than 0 files"), "{why}");
    let way_on = "If it holds no password, key, token or other sign-in, a copy with one name \
                  only needs no such look.";
    assert!(why.ends_with(way_on), "{why}");
    for word in ["forgejo", "smaller folder", "stopped in"] {
        assert!(!why.contains(word), "{why}");
    }
}

#[test]
fn a_large_steam_library_doesnt_stop_a_hard_linked_project_file() {
    let s = Scratch::new("steam");
    let project = s.project();
    s.file(&project.join("notes.txt"), "x");
    s.hard_link(&project.join("notes.txt"), &project.join("notes-too.txt"));
    // The library lies behind a link too, as on a second drive, and so do the
    // whole of one Steam folder and the sign-ins of another.
    let drive = s.home().join("drive");
    let steam = drive.join("Steam");
    s.link(&steam, &s.home().join(".local/share/Steam"));
    s.link(&drive.join("library"), &steam.join("steamapps"));
    s.link(&drive.join("steam-config"), &steam.join("config"));
    for n in 0..20 {
        s.file(&drive.join("library/common").join(n.to_string()), "x");
        s.file(&steam.join("compatibilitytools.d").join(n.to_string()), "x");
    }
    let sign_ins = [
        drive.join("steam-config/config.vdf"),
        steam.join("local.vdf"),
        steam.join("ssfn123"),
        steam.join("userdata/1/config/localconfig.vdf"),
    ];
    for file in &sign_ins {
        s.file(file, "fake");
    }
    let policy = s.policy();
    let targets = |path: &str| {
        let call = Call::read(&TOOLS, "read", json!({ "path": path })).unwrap();
        policy.targets(&session(&project), &call, Budget::of(0, 15))
    };
    let stopped = targets("notes.txt").err();
    assert!(stopped.is_none(), "{stopped:?}");
    // A sign-in keeps being known under another name.
    for (n, file) in sign_ins.iter().enumerate() {
        let link = format!("linked-{n}");
        s.hard_link(file, &project.join(&link));
        assert!(refused(&policy, &project, "read", &link), "{file:?}");
    }
    // The rest is closed by its name, though not by another one.
    let asking = s.policy().asking_outside();
    for name in ["steamapps/common/0", "compatibilitytools.d/0"] {
        let path = s.home().join(".local/share/Steam").join(name);
        assert!(closed(&asking, &project, &path), "{name}");
    }
    let by_another_name = project.join("game");
    s.hard_link(&drive.join("library/common/0"), &by_another_name);
    assert!(!refused(&policy, &project, "read", "game"));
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
    let policy = s.policy().asking_outside();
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
    let policy = s.policy().asking_outside();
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
    let why = policy.approve(to_other).unwrap_err().to_string();
    let owners = "changed place while the card was open, so it is not what you approved";
    assert!(why.contains(owners), "{why}");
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

    // Also outside the folder, where the rule for that would hide these.
    let policy = s.policy().asking_outside();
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
        "sub/.config/hg/hgrc".into(),
        "sub/.config/git/config".into(),
        at_home(".hgrc"),
        at_home(".config/hg/hgrc"),
        at_home("bare/config"),
        // No name list holds this one: only the bare repository closes it.
        at_home("bare/hooks/pre-receive"),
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
    let policy = s.policy().asking_outside();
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
    let why = policy.approve(card).unwrap_err().to_string();
    // Not only because this way gives no pass for a change.
    assert!(!why.contains("only from a card"), "{why}");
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
    let policy = s.policy().asking_outside();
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
    let policy = s.policy().asking_outside();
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

/// A chat in a worktree of Rook's (see docs/rook-chat.md) needs no rule of its
/// own: the worktree is its folder, and all else is outside.
#[test]
fn a_chat_in_a_worktree_changes_that_worktree_and_nothing_else() {
    let s = Scratch::new("own-worktree");
    let main = s.project();
    s.repository(&main, "");
    s.file(&main.join("main.txt"), "x");
    let projects = main.parent().unwrap().to_path_buf();
    let worktree = |name: &str| {
        let top = projects.join(".rook-worktrees/app").join(name);
        let own = main.join(".git/worktrees").join(name);
        s.file(&own.join("commondir"), "../..\n");
        s.file(&own.join("HEAD"), "ref: refs/heads/rook/x\n");
        s.file(&own.join("gitdir"), &format!("{}/.git\n", top.display()));
        s.file(&top.join(".git"), &format!("gitdir: {}\n", own.display()));
        s.file(&top.join("note.txt"), "x");
        top
    };
    let (one, two) = (worktree("one"), worktree("two"));
    let policy = s.policy();
    assert_eq!(policy.session_folder(&one).unwrap(), one);
    assert!(!refused(&policy, &one, "write", "note.txt"));
    assert!(!refused(&policy, &one, "write", "new.txt"));
    assert!(!refused(&policy, &one, "read", "note.txt"));
    for path in [
        main.join("main.txt"),
        main.join(".git/config"),
        main.join(".git/refs/heads/main"),
        two.join("note.txt"),
    ] {
        let path = path.to_str().unwrap();
        assert!(refused(&policy, &one, "write", path), "{path}");
        assert!(refused(&policy, &one, "read", path), "{path}");
    }
    // The Git rule holds by itself too.
    let anywhere = s.policy().asking_outside();
    for path in [
        main.join(".git/config"),
        main.join(".git/refs/heads/HEAD"),
        main.join(".git/worktrees/one/gitdir"),
        one.join(".git"),
    ] {
        let path = path.to_str().unwrap();
        assert!(refused(&anywhere, &one, "write", path), "{path}");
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
    assert!(closed(&s.policy().asking_outside(), &s.project(), &path));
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
    let policy = s.policy().asking_outside();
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

/// Why a call is refused.
fn why(policy: &Policy, folder: &Path, tool: &str, path: &str) -> String {
    match judge(policy, folder, tool, path) {
        Verdict::Refuse(why) => why.to_string(),
        Verdict::Ask(_) => panic!("{path} got a card"),
    }
}

const OUTSIDE: &str = "outside this chat's folder";

#[test]
fn a_read_outside_the_sessions_folder_gets_no_card() {
    let s = Scratch::new("folder-only");
    let project = s.project();
    let beside = project.with_file_name("beside");
    s.file(&beside.join("a.txt"), "x");
    s.file(&project.join("sub/note.txt"), "x");
    s.link(&beside.join("a.txt"), &project.join("to-file"));
    s.link(&beside, &project.join("to-folder"));
    s.link(Path::new("../beside/a.txt"), &project.join("relative"));
    s.link(&project.join("to-file"), &project.join("twice"));
    s.link(Path::new("sub"), &project.join("to-sub"));
    s.dir(&project.join("sub/deeper"));
    s.link(Path::new("sub/deeper"), &project.join("deep"));
    let policy = s.policy();
    let absolute = |path: &Path| path.to_str().unwrap().to_string();
    let outside = [
        "/etc/hosts".to_string(),
        "/".into(),
        "..".into(),
        "../beside".into(),
        "../beside/a.txt".into(),
        "sub/../../beside/a.txt".into(),
        absolute(&beside.join("a.txt")),
        "to-file".into(),
        "to-folder".into(),
        "to-folder/a.txt".into(),
        "relative".into(),
        "twice".into(),
        // The kernel stays inside; a program that takes `..` out first leaves.
        "deep/../../sub/note.txt".into(),
        // And the other way round.
        "to-folder/../sub/note.txt".into(),
    ];
    for tool in ["read", "grep", "list"] {
        let judged = |path: &str| match tool {
            "list" => Call::read(&TOOLS, tool, json!({ "paths": ["sub", path] })),
            _ => Call::read(&TOOLS, tool, json!({ "path": path })),
        };
        for path in &outside {
            let verdict = policy.judge(&session(&project), judged(path).unwrap());
            let Verdict::Refuse(why) = verdict else {
                panic!("{tool} {path} got a card");
            };
            assert!(why.to_string().contains(OUTSIDE), "{tool} {path}: {why}");
        }
    }
    for path in [
        "sub/note.txt",
        ".",
        "sub/..",
        "to-sub/note.txt",
        "sub/../sub/note.txt",
        &absolute(&project.join("sub/note.txt")),
    ] {
        assert!(!refused(&policy, &project, "read", path), "{path}");
    }
    // It says what the owner can do, going by what was named: a path into the
    // folder by way of a link outside it, too.
    let advice = "If it is already in that folder, name it by its path inside it. \
                  If it holds no password, key, token or other sign-in, you can put a copy of it \
                  there.";
    let way_in = s.root.join("way-in");
    s.link(&project, &way_in);
    for path in ["/etc/hosts".into(), absolute(&way_in.join("sub/note.txt"))] {
        let why = why(&policy, &project, "read", &path);
        assert!(why.ends_with(advice), "{path}: {why}");
    }
    // A link in the folder that leads out is called that, and its own path
    // inside is no way in. Neither is a path that only goes out and back.
    let by_link = "is or goes through a link that leads outside";
    let copy_it = "If what it leads to holds no password, key, token or other sign-in, you can \
                   put a copy of it in the folder.";
    for path in [
        "to-file".into(),
        "to-folder".into(),
        "to-folder/a.txt".into(),
        "relative".into(),
        "twice".into(),
        absolute(&project.join("to-file")),
    ] {
        let why = why(&policy, &project, "read", &path);
        assert!(why.contains(by_link), "{path}: {why}");
        assert!(why.ends_with(copy_it), "{path}: {why}");
        assert!(!why.contains("path inside it"), "{path}: {why}");
    }
    for path in ["to-folder/../sub/note.txt", "../beside/../app/sub/note.txt"] {
        let why = why(&policy, &project, "read", path);
        assert!(!why.contains(by_link), "{path}: {why}");
    }
    // What holds the chat's folder can't be copied into it.
    s.link(Path::new(".."), &project.join("up"));
    for path in [
        "..".into(),
        "../..".into(),
        "/".into(),
        absolute(&s.home()),
        "up".into(),
    ] {
        let why = why(&policy, &project, "read", &path);
        assert!(why.ends_with("can be read."), "{path}: {why}");
    }
    // A change there is refused too, and told what changing elsewhere takes.
    let changed = why(&policy, &project, "write", "../beside/a.txt");
    assert!(changed.contains(OUTSIDE), "{changed}");
    assert!(changed.contains("can't be changed here"), "{changed}");
    // A loop that stays inside is refused for what it is.
    s.link(&project.join("loop"), &project.join("loop"));
    assert!(!why(&policy, &project, "read", "loop").contains(OUTSIDE));
}

/// A listing only names a link that leads out. A search would read through it.
#[test]
fn a_link_out_of_the_folder_is_listed_but_stops_a_search() {
    let (s, token) = with_token("links-out");
    let project = s.project();
    let beside = project.with_file_name("beside");
    let target = beside.join("target");
    s.dir(&project.join("sub"));
    s.link(&target, &project.join("sub/out"));
    let policy = s.policy();
    let told = || why(&policy, &project, "grep", ".");
    let listed = || !refused(&policy, &project, "read", ".");

    let missing = told();
    assert!(missing.contains("sub/out"), "{missing}");
    assert!(missing.contains("leads outside"), "{missing}");
    assert!(!missing.contains("beside"), "{missing}");
    assert!(listed());

    // Whatever lies there, the answers stay the same: nothing there is looked
    // at.
    s.file(&target, "x");
    assert_eq!(told(), missing, "a file");
    assert!(listed(), "a file");
    fs::remove_file(&target).unwrap();
    // A folder that would be refused if it were looked at.
    s.file(&target.join("Cookies"), "x");
    s.link(&token, &target.join("deeper"));
    assert_eq!(told(), missing, "a folder with a profile and a link");
    assert!(listed(), "a folder with a profile and a link");
    fs::set_permissions(&beside, fs::Permissions::from_mode(0o000)).unwrap();
    let closed = (told(), listed());
    fs::set_permissions(&beside, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(closed, (missing, true), "in a folder Rook can't open");

    // A link to a private place is told by no more than its own name.
    fs::remove_file(project.join("sub/out")).unwrap();
    s.link(&token, &project.join("sub/out"));
    let why = told();
    assert!(why.contains("leads outside"), "{why}");
    assert!(!why.contains("forgejo"), "{why}");
    assert!(listed(), "a link to a token");
}

#[test]
fn a_refusal_of_an_outside_path_says_nothing_about_what_is_there() {
    let s = Scratch::new("no-telling");
    let project = s.project();
    let beside = project.with_file_name("beside");
    let policy = s.policy();
    let told = || why(&policy, &project, "read", "../beside/a");
    let missing = told();
    s.link(Path::new("gone"), &beside.join("a"));
    assert_eq!(told(), missing, "a link to nothing");
    fs::remove_file(beside.join("a")).unwrap();
    s.file(&beside.join("a"), "x");
    assert_eq!(told(), missing, "a file");
    fs::set_permissions(&beside, fs::Permissions::from_mode(0o000)).unwrap();
    let closed = told();
    fs::set_permissions(&beside, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(closed, missing, "in a folder Rook can't open");
    fs::remove_file(beside.join("a")).unwrap();
    s.dir(&beside.join("a"));
    assert_eq!(told(), missing, "a folder");
}

#[test]
fn a_private_place_outside_keeps_its_own_message() {
    let (s, token) = with_token("outside-private");
    let project = s.project();
    s.link(&token, &project.join("to-token"));
    s.link(&s.root.join("elsewhere"), &project.join(".ssh"));
    let policy = s.policy();
    let token = token.to_str().unwrap();
    for path in [
        token,
        // By where the link in the folder leads.
        "to-token",
        // By the name it was given.
        ".ssh/key",
        "/proc/self/environ",
    ] {
        let why = why(&policy, &project, "read", path);
        assert!(why.contains("private places"), "{path}: {why}");
    }
}

/// What a folder holds that a Chromium, Electron or Firefox app keeps sign-ins
/// in.
const PROFILE: [&str; 8] = [
    "Cookies",
    "Network/Cookies",
    "Login Data",
    "Local State",
    "Local Storage/leveldb/000003.log",
    "logins.json",
    "key4.db",
    "cookies.sqlite",
];

#[test]
fn an_apps_profile_folder_is_closed_whatever_its_name() {
    for marker in PROFILE {
        let s = Scratch::new("profile");
        let project = s.project();
        let app = s.home().join(".config/some-app");
        let inner = project.join("sub/anything");
        for folder in [&app, &inner] {
            s.file(&folder.join(marker), "fake");
            s.file(&folder.join("config.json"), "fake");
        }
        let policy = s.policy();
        let home = s.home();
        for (folder, path) in [
            (&home, ".config/some-app/config.json"),
            (&home, ".config/some-app"),
            (&project, "sub/anything/config.json"),
            (&project, "sub/anything"),
        ] {
            let why = why(&policy, folder, "read", path);
            assert!(why.contains("sign-ins"), "{marker} {path}: {why}");
        }
        // A search that would meet it.
        assert!(refused(&policy, &project, "grep", "."), "{marker}");
        assert!(policy.session_folder(&app).is_err(), "{marker}");
        // The engine's sandbox leaves it out.
        let view = policy.view(&home, false).unwrap();
        let found = view.survey(&home, false, &|| false).unwrap();
        for folder in [&app, &inner] {
            assert!(found.left_out.contains(folder), "{marker}: {folder:?}");
        }
    }
}

#[test]
fn a_profile_made_after_the_look_is_closed_at_the_call() {
    let s = Scratch::new("late-profile");
    let project = s.project();
    s.file(&project.join("sub/token.json"), "x");
    let policy = s.policy();
    let home = s.home();
    let view = policy.view(&home, false).unwrap();
    assert!(
        view.survey(&home, false, &|| false)
            .unwrap()
            .left_out
            .is_empty()
    );
    let card = ask(&policy, &project, "read", "sub/token.json");
    s.file(&project.join("sub/Cookies"), "fake");
    assert!(policy.approve(card).is_err());
    assert!(refused(&policy, &project, "read", "sub/token.json"));
}

/// The owner can only do something about a profile they can find.
#[test]
fn a_profile_refusal_names_the_folder_and_the_file_that_closed_it() {
    let s = Scratch::new("profile-named");
    let project = s.project();
    s.file(&project.join("sub/app/config.json"), "x");
    let app = project.join("sub/app");
    for (marker, named) in [
        ("Cookies", "Cookies"),
        ("logins.json", "logins.json"),
        ("Local Storage/leveldb/000003.log", "Local Storage/leveldb"),
    ] {
        let file = app.join(marker);
        s.file(&file, "fake");
        let policy = s.policy();
        let closed_by = format!(
            "Rook treats {app:?} as an app's profile because it holds {named:?}. \
             If it isn't one, you can move or rename {named:?}."
        );
        for (tool, path) in [
            ("read", "sub/app/config.json"),
            // Listing or searching a folder above it is refused too.
            ("read", "."),
            ("grep", "sub"),
        ] {
            let why = why(&policy, &project, tool, path);
            assert!(why.contains(&closed_by), "{tool} {path}: {why}");
        }
        let bound = policy.session_folder(&app).unwrap_err().to_string();
        assert!(bound.contains(&closed_by), "{bound}");
        fs::remove_file(&file).unwrap();
        let _ = fs::remove_dir(app.join("Local Storage/leveldb"));
    }

    // A folder above the chat's own is named to the owner who chooses the
    // folder, and to no call of an engine.
    let above = project.with_file_name("Cookies");
    s.file(&above, "fake");
    let policy = s.policy();
    let bound = policy.session_folder(&project).unwrap_err().to_string();
    let closed_by = format!("{:?} as an app's profile", above.parent().unwrap());
    assert!(bound.contains(&closed_by), "{bound}");
    let why = why(&policy, &project, "read", "sub/app/config.json");
    assert!(why.contains("sign-ins"), "{why}");
    assert!(!why.contains("holds"), "{why}");
}

/// The path as named and the path it leads to each count by themselves.
#[test]
fn a_link_into_or_out_of_a_profile_is_closed() {
    let s = Scratch::new("profile-links");
    let project = s.project();
    for name in ["app/Cookies", "app/config.json", "note.txt"] {
        s.file(&project.join(name), "x");
    }
    s.link(Path::new("app/config.json"), &project.join("into"));
    s.link(Path::new("../note.txt"), &project.join("app/out"));
    let policy = s.policy();
    for path in ["into", "app/out"] {
        let why = why(&policy, &project, "read", path);
        assert!(why.contains("sign-ins"), "{path}: {why}");
    }
}

/// One stray file must not close the whole home folder.
#[test]
fn the_home_folder_and_those_above_it_are_no_profile() {
    let s = Scratch::new("stray");
    let project = s.project();
    s.file(&project.join("note.txt"), "x");
    for folder in [s.home(), s.root.clone()] {
        s.file(&folder.join("Cookies"), "x");
    }
    // A home named through a link is one under both names.
    let linked = s.root.join("home-link");
    s.link(&s.home(), &linked);
    let named = linked.join("Documents/Projects/app/note.txt");
    let policy = Policy::new(s.var(&[("HOME", linked.into())])).unwrap();
    assert!(!refused(&policy, &project, "read", "note.txt"));
    assert!(policy.session_folder(&s.home()).is_ok());
    // A path spelled through the link is outside the folder, so only without
    // that rule does it get as far as this one.
    let policy = policy.asking_outside();
    assert!(!refused(&policy, &project, "read", named.to_str().unwrap()));
}

#[test]
fn the_source_code_of_an_electron_app_is_not_a_profile() {
    let s = Scratch::new("electron-source");
    let project = s.project();
    for name in [
        "package.json",
        "src/main.js",
        "src/cookies.js",
        "src/cookies/index.js",
        "src/Cookies/banner.svg",
        "Local Storage/notes.md",
        "docs/leveldb/a.md",
        "node_modules/electron/index.js",
        "node_modules/level/package.json",
        "test/fixtures/Preferences",
        "test/fixtures/logins.json.example",
        "data/sessions.sqlite",
    ] {
        s.file(&project.join(name), "x");
    }
    let policy = s.policy();
    for path in ["package.json", "src/main.js", "src/Cookies/banner.svg"] {
        assert!(!refused(&policy, &project, "read", path), "{path}");
    }
    assert!(!refused(&policy, &project, "grep", "."));
    let view = policy.view(&project, false).unwrap();
    let found = view.survey(&project, false, &|| false).unwrap();
    assert!(found.left_out.is_empty(), "{:?}", found.left_out);
}

/// What the policy says about a call in a session of `mode`.
fn judge_in(mode: Mode, policy: &Policy, folder: &Path, tool: &str, path: &str) -> Verdict {
    let session = Session {
        mode,
        ..session(folder)
    };
    let input = match tool {
        "list" => json!({ "paths": [path] }),
        _ => json!({ "path": path }),
    };
    policy.judge(&session, Call::read(&TOOLS, tool, input).unwrap())
}

/// The call that waits, in a session that reads without asking.
fn reading(policy: &Policy, folder: &Path, tool: &str, path: &str) -> Approval {
    match judge_in(Mode::ReadInFolder, policy, folder, tool, path) {
        Verdict::Ask(approval) => *approval,
        Verdict::Refuse(why) => panic!("{path}: {why}"),
    }
}

/// Whether that mode says yes to it, without a card.
fn unasked(policy: &Policy, folder: &Path, tool: &str, path: &str) -> bool {
    reading(policy, folder, tool, path).by_mode()
}

#[test]
fn only_reading_and_searching_go_without_a_card_and_only_in_that_mode() {
    let s = Scratch::new("by-mode");
    let project = s.project();
    s.file(&project.join("note.txt"), "x");
    s.file(&project.join("sub/a.txt"), "x");
    let policy = s.policy();
    for (tool, path) in [
        ("read", "note.txt"),
        ("read", "missing"),
        ("read", "."),
        ("list", "sub"),
        ("grep", "."),
        ("grep", "note.txt"),
    ] {
        assert!(unasked(&policy, &project, tool, path), "{tool} {path}");
        let always = judge_in(Mode::AskAlways, &policy, &project, tool, path);
        assert!(
            matches!(always, Verdict::Ask(approval) if !approval.by_mode()),
            "{tool} {path}"
        );
    }
    assert!(!unasked(&policy, &project, "write", "note.txt"));
    assert!(!unasked(&policy, &project, "write", "new.txt"));
}

#[test]
fn the_mode_says_yes_only_inside_a_folder_that_holds_no_home() {
    let s = Scratch::new("by-mode-where");
    let project = s.project();
    let note = "Documents/Projects/app/note.txt";
    s.file(&s.home().join(note), "x");
    s.file(&s.home().join("note.txt"), "x");
    let beside = project.with_file_name("beside");
    s.file(&beside, "x");
    // Were a read outside the folder not refused, it would still get a card.
    let asking = s.policy().asking_outside();
    assert!(unasked(&asking, &project, "read", "note.txt"));
    assert!(!unasked(
        &asking,
        &project,
        "read",
        beside.to_str().unwrap()
    ));

    let policy = s.policy();
    let home = s.home();
    assert!(!unasked(&policy, &home, "read", "note.txt"));
    assert!(!unasked(&policy, &home, "read", note));
    let above = format!("home/{note}");
    assert!(!unasked(&policy, &s.root, "read", &above));
    assert!(unasked(
        &policy,
        &home.join("Documents"),
        "read",
        "Projects/app/note.txt"
    ));

    // Also where HOME leads to the folder by a link.
    let way = s.root.join("way-home");
    s.link(&home, &way);
    let linked = Policy::new(s.var(&[("HOME", way.into())])).unwrap();
    assert!(!unasked(&linked, &home, "read", "note.txt"));
    assert!(unasked(&linked, &project, "read", "note.txt"));
}

/// Files that can hold a sign-in or personal data and stay open to a yes, below
/// a project.
/// Written out again here, so that a name can't leave the list unnoticed.
const STILL_ASKS: &[&str] = &[
    ".yarnrc",
    "gradle.properties",
    "settings.xml",
    "settings-security.xml",
    "nuget.config",
    "auth.json",
    "pip.conf",
    "key.properties",
    "keystore.properties",
    "credentials",
    "credentials.json",
    "credentials.csv",
    "accessKeys.csv",
    "token.json",
    "serviceAccountKey.json",
    "service-account.json",
    "my-service-account-key.json",
    "serviceaccount.json",
    "my_service_account_key.json",
    "app-firebase-adminsdk-x1.json",
    "client_secret.json",
    "client_secret_1.apps.json",
    "kubeconfig",
    "prod.kubeconfig",
    "kubeconfig.yaml",
    "prod-kubeconfig-eu.yml",
    "alice_accessKeys.csv",
    "db_credentials.csv",
    "terraform.tfstate.backup",
    ".dockercfg",
    ".htpasswd",
    "secrets.json",
    "secrets.yaml",
    "secrets.yml",
    "secrets.toml",
    // All that lies below a folder for secrets.
    "secrets/notes.txt",
    ".secrets/notes.txt",
    "deploy/secrets/prod/a.txt",
    "id_rsa",
    "id_dsa",
    "id_ecdsa",
    "id_ed25519",
    // Variables and settings.
    ".env",
    ".envrc",
    ".env.local",
    ".env_prod",
    "prod.env",
    "env.local",
    "env.example",
    "env.production",
    "env.sh",
    ".dev.vars",
    "local.settings.json",
    "wp-config.php",
    "app/etc/env.php",
    // By how the name ends.
    "prod.tfvars",
    "prod.tfvars.json",
    "terraform.tfstate",
    "out.tfplan",
    "server.pem",
    "server.key",
    "AuthKey_1.p8",
    "cert.p12",
    "cert.pfx",
    "deploy.ppk",
    "private.asc",
    "home.ovpn",
    "store.jks",
    "store.keystore",
    // Histories.
    ".bash_history",
    ".zsh_history",
    ".zhistory",
    ".sh_history",
    "fish_history",
    ".psql_history",
    ".mysql_history",
    ".sqlite_history",
    ".rediscli_history",
    ".python_history",
    ".node_repl_history",
    ".irb_history",
    // Copies, also of a copy.
    ".env~",
    "#.env#",
    "server.pem.bak",
    "id_rsa.old",
    "credentials.json.orig",
    ".npmrc.save",
    "auth.json.backup",
    "#secrets.yml#.bak.old~",
    "env.local.bak",
    // Database files and exports of them, which can hold personal data.
    "app.db",
    "app.db3",
    "app.sqlite",
    "app.sqlite3",
    "cache.sqlitedb",
    "events.duckdb",
    "events.duckdb.wal",
    "clients.dbf",
    "old.mdb",
    "crm.accdb",
    "shop.mdf",
    "users.ibd",
    "users.MYD",
    "dump.rdb",
    "app.realm",
    "vault.kdbx",
    "export.bacpac",
    "backup.dump",
    "expdat.dmp",
    "Thumbs.db",
    // What SQLite keeps beside a database, and copies.
    "app.db-wal",
    "app.db-shm",
    "app.db-journal",
    "app.sqlite3-wal",
    "app.db.bak",
    "app.db-wal.bak",
    // Backups whose name doesn't say what they hold.
    "shop.bak",
    "shop.backup",
    "SHOP.BAK",
    "Makefile.bak",
    // A leading dot is no ending.
    ".profile.bak",
    // Copied once more.
    "shop.bak.bak",
    "shop.bak~",
    "shop.backup.old",
    "shop.old.bak",
    "#shop.bak#",
    // With nothing before the ending.
    ".bak",
    ".backup",
    ".bak~",
    // A dot just before the ending starts no ending either.
    "shop..bak",
    // Git's settings, where a remote's address can hold a token.
    ".git/config",
    ".git/config.worktree",
    ".git/config.bak",
    ".git/config.old",
    ".git/modules/x/config",
    "project.git/config",
    "deep/mirror.git/refs/config.worktree",
    // Names that are closed below the home folder only.
    ".npmrc",
    ".yarnrc.yml",
    ".bundle/config",
    ".m2/settings.xml",
    ".cargo/config.toml",
    ".claude/settings.json",
    // The engines' own settings.
    "opencode.json",
    ".mcp.json",
    // Whatever the letters' case.
    "Server.PEM",
    ".ENV",
    "Credentials",
];

#[test]
fn a_file_on_the_list_by_name_still_gets_a_card() {
    let s = Scratch::new("may-hold");
    let project = s.project();
    let policy = s.policy();
    for (n, name) in STILL_ASKS.iter().enumerate() {
        let folder = format!("{n}");
        if name.starts_with(".git/") {
            s.repository(&project.join(&folder), "");
        }
        let file = format!("{folder}/{name}");
        s.file(&project.join(&file), "x");
        assert!(!unasked(&policy, &project, "read", &file), "read {name}");
        assert!(!unasked(&policy, &project, "grep", &folder), "grep {name}");
        assert!(!unasked(&policy, &project, "grep", &file), "grep {name}");
        // A listing reads no file.
        assert!(unasked(&policy, &project, "list", &folder), "list {name}");
    }
    // Also before it exists.
    assert!(!unasked(&policy, &project, "read", "later/.env"));
    // A listing of a folder whose own name is on the list does ask.
    s.file(&project.join("later/secrets/a.txt"), "x");
    assert!(!unasked(&policy, &project, "list", "later/secrets"));
    // So does one of a folder that is named as a backup.
    s.file(&project.join("later/shop.backup/a.txt"), "x");
    assert!(!unasked(&policy, &project, "list", "later/shop.backup"));

    // Names that only look alike don't.
    let ordinary = [
        "note.txt",
        "config",
        "src/config.worktree",
        "env",
        "environment.md",
        "key.txt",
        "settings.json",
        "config.json",
        "secrets.md",
        "gradle-wrapper.properties",
        "Cargo.toml",
        ".gitignore",
        "git/config",
        "digit/config",
        "app.github/config",
        "my-secrets/a.txt",
        "secrets-example/a.txt",
        "id_rsa.pub",
        "tokens.json",
        "my-token.json",
        "service.json",
        "account-service.json",
        "service-account.yaml",
        "firebase-adminsdk.json",
        "service_account.yaml",
        "serviceaccounts.json",
        "kube-config.yaml",
        "kubeconfig-notes.txt",
        "accesskeys.md",
        "credentials.csvx",
        "environment.php",
        // How a database is built, and names that only look like one.
        "schema.sql",
        "data.sql.bak",
        "db.py",
        "db.json",
        "app.db.md",
        "app.dbg",
        "sqlite.rs",
        "dump.txt",
        "wal.md",
        "change-journal",
        "client.json",
        "client_secret.ts",
        "kubeconfig.md",
        "keys.properties",
        "local.settings.ts",
        "bash_history.txt",
        "history.md",
        "#notes#",
        "old",
        "bold",
        // A backup that keeps its ending says what it holds.
        "main.rs.bak",
        "notes.txt.backup",
        "note.txt.bak",
        "v1.2.bak",
        ".eslintrc.json.bak",
        "main.rs.bak.bak",
        // The other copy endings alone.
        "shop.old",
        "shop.orig",
        "shop.save",
        "shop~",
        // Only the beginning of an ending.
        ".bakery",
        // Source code, and a copy of it.
        "dotenv.ts",
        "env.ts",
        "env.d.ts",
        "env.tsx",
        "env.mts",
        "env.cts",
        "env.js",
        "env.jsx",
        "env.mjs",
        "env.cjs",
        "env.py",
        "env.rb",
        "env.go",
        "env.rs",
        "env.local.php",
        "env.java",
        "env.kt",
        "env.swift",
        "env.cs",
        "env.c",
        "env.h",
        "env.cpp",
        "env.hpp",
        "env.ts.bak",
    ];
    for name in ordinary {
        let file = format!("ordinary/{name}");
        s.file(&project.join(&file), "x");
        assert!(unasked(&policy, &project, "read", &file), "read {name}");
    }
    assert!(unasked(&policy, &project, "grep", "ordinary"));
}

#[test]
fn a_listed_name_written_with_capitals_still_matches() {
    let (runs, patterns) = sign_ins::matchers(&["*.PEM", "Env.PHP"]);
    assert!(sign_ins::fits("server.pem", &patterns[0]));
    assert!(runs.holds(Path::new("/p/env.php")));
}

#[test]
fn the_settings_of_a_git_folder_get_a_card_whatever_it_is_called() {
    let s = Scratch::new("git-settings");
    let project = s.project();
    // A Git folder kept apart, a worktree's own folder, and no Git folder.
    for file in [
        "apart/HEAD",
        "apart/objects/a",
        "apart/config",
        "apart/config.worktree",
        "apart/config.old",
        "own/HEAD",
        "own/commondir",
        "own/config.worktree",
        "half/HEAD",
        "half/config",
    ] {
        s.file(&project.join(file), "x");
    }
    let policy = s.policy();
    for file in [
        "apart/config",
        "apart/config.worktree",
        "apart/config.old",
        "own/config.worktree",
    ] {
        assert!(!unasked(&policy, &project, "read", file), "{file}");
    }
    for folder in ["apart", "own"] {
        assert!(!unasked(&policy, &project, "grep", folder), "{folder}");
    }
    // Only the settings, and a `HEAD` alone makes no Git folder.
    assert!(unasked(&policy, &project, "read", "apart/HEAD"));
    assert!(unasked(&policy, &project, "read", "half/config"));
    assert!(unasked(&policy, &project, "grep", "half"));
}

#[test]
fn a_home_named_by_a_link_inside_the_folder_still_counts() {
    let s = Scratch::new("home-link-inside");
    let project = s.project();
    s.file(&project.join("note.txt"), "x");
    let elsewhere = s.root.join("elsewhere");
    s.dir(&elsewhere);
    let home = project.join("home");
    s.link(&elsewhere, &home);
    let linked = Policy::new(s.var(&[("HOME", home.into())])).unwrap();
    assert!(!unasked(&linked, &project, "read", "note.txt"));
    assert!(unasked(&s.policy(), &project, "read", "note.txt"));
}

#[test]
fn a_link_or_a_second_name_doesnt_hide_what_needs_a_card() {
    let s = Scratch::new("may-hold-links");
    let project = s.project();
    for file in [".env", "note.txt", "deep/.env"] {
        s.file(&project.join(file), "x");
    }
    // By the name a link leads to, and by the link's own.
    s.link(Path::new(".env"), &project.join("shown"));
    s.link(Path::new("note.txt"), &project.join("key.pem"));
    s.link(Path::new("../.env"), &project.join("to-real/shown"));
    s.link(Path::new("../note.txt"), &project.join("to-name/a.env"));
    s.link(Path::new("../deep"), &project.join("to-folder/in"));
    s.file(&project.join("two/a"), "x");
    s.hard_link(&project.join("two/a"), &project.join("two/b"));
    s.link(Path::new("../two"), &project.join("to-two/in"));
    // Only the link's own count of names tells: neither name is on a list.
    s.link(Path::new("../two/a"), &project.join("to-second/shown"));
    let policy = s.policy();
    for file in ["shown", "key.pem", "two/a"] {
        assert!(!unasked(&policy, &project, "read", file), "{file}");
    }
    for folder in [
        "to-real",
        "to-name",
        "to-folder",
        "two",
        "to-two",
        "to-second",
    ] {
        assert!(!unasked(&policy, &project, "grep", folder), "{folder}");
    }
    // A folder has several names by nature.
    s.file(&project.join("plain/sub/a.txt"), "x");
    assert!(unasked(&policy, &project, "read", "plain"));
    assert!(unasked(&policy, &project, "grep", "plain"));
}

#[test]
fn a_yes_by_the_mode_passes_only_what_still_needs_no_card() {
    let s = Scratch::new("by-mode-again");
    let project = s.project();
    let note = project.join("note.txt");
    s.file(&note, "x");
    let policy = s.policy();
    let approve = |approval: Approval| policy.approve(approval).map(drop);

    assert!(approve(reading(&policy, &project, "read", "note.txt")).is_ok());

    let search = reading(&policy, &project, "grep", ".");
    let owners = match judge_in(Mode::AskAlways, &policy, &project, "grep", ".") {
        Verdict::Ask(approval) => *approval,
        Verdict::Refuse(why) => panic!("{why}"),
    };
    s.file(&project.join(".env"), "x");
    // No card was shown and the owner approved nothing, so neither is said.
    let said_of_the_mode = |approval: Approval, what: &str, named: &str| {
        let why = approve(approval).unwrap_err().to_string();
        assert!(why.starts_with(what), "{why}");
        let unread = format!("since Rook looked, so \"{named}\" was not read");
        assert!(why.contains(&unread), "{why}");
        assert!(!why.contains("card") && !why.contains("approved"), "{why}");
    };
    let came_in = "something that may hold a sign-in or personal data, or has a second name, \
                   came into what it reads";
    said_of_the_mode(search, came_in, ".");
    // The owner's own yes still counts.
    assert!(approve(owners).is_ok());

    let read = reading(&policy, &project, "read", "note.txt");
    s.hard_link(&note, &project.join("second-name"));
    said_of_the_mode(read, came_in, "note.txt");

    // A file swapped for another is refused as after a card.
    s.file(&project.join("a.txt"), "x");
    s.file(&project.join("b.txt"), "y");
    let read = reading(&policy, &project, "read", "a.txt");
    fs::rename(project.join("b.txt"), project.join("a.txt")).unwrap();
    said_of_the_mode(read, "a file changed place", "a.txt");
}

#[test]
fn what_the_engine_reads_besides_counts_for_the_mode() {
    let s = Scratch::new("by-mode-also");
    let project = s.project();
    s.file(&project.join("note.txt"), "x");
    let policy = s.policy();
    let brings = |file: PathBuf| {
        let mut approval = reading(&policy, &project, "read", "note.txt");
        approval.brings(vec![project.join("AGENTS.md"), file.clone()]);
        assert_eq!(approval.also()[1], file);
        approval.by_mode()
    };
    assert!(brings(project.join("sub/AGENTS.md")));
    assert!(!brings(project.with_file_name("AGENTS.md")));
    assert!(!brings(project.join("sub/.env")));
    // It never turns a card into a yes.
    let Verdict::Ask(mut approval) =
        judge_in(Mode::AskAlways, &policy, &project, "read", "note.txt")
    else {
        panic!("refused");
    };
    approval.brings(Vec::new());
    assert!(!approval.by_mode());
}

#[test]
fn no_mode_changes_what_is_refused() {
    let (s, token) = with_token("by-mode-refused");
    let project = s.project();
    let beside = project.with_file_name("beside");
    s.file(&beside, "x");
    s.repository(&project, "");
    s.link(&token, &project.join("to-token"));
    s.link(&beside, &project.join("to-beside"));
    s.hard_link(&token, &project.join("sub/also-token"));
    let policy = s.policy();
    let token = token.to_str().unwrap();
    for (tool, path) in [
        ("read", token),
        ("read", "../beside"),
        ("read", "to-token"),
        ("read", "to-beside"),
        ("read", "sub/also-token"),
        ("grep", "."),
        ("grep", "sub"),
        ("write", ".git/hooks/pre-commit"),
        ("write", ".claude/settings.json"),
        ("write", "sub/also-token"),
    ] {
        let refusal = |mode| match judge_in(mode, &policy, &project, tool, path) {
            Verdict::Refuse(why) => why.to_string(),
            Verdict::Ask(_) => panic!("{mode:?}: {tool} {path} wasn't refused"),
        };
        let [always, in_folder] = Mode::ALL.map(refusal);
        assert_eq!(always, in_folder, "{tool} {path}");
    }
}
