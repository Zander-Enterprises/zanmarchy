//! The deny list: the places no engine may read or write, in any mode and
//! whatever the owner approves. See docs/rook-engines.md.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, Metadata};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, OnceLock};

use serde_json::Value;

use super::Refusal;
use super::paths::{self, Budget, Found, Id, Lost};
use super::view::still_wanted;

/// Below the home folder only: a project may have one of its own, so in a copy
/// of a home folder only the sign-in files in them are refused
/// (`COPIED_SIGN_INS`). No mode reads one of them without a card, wherever it
/// lies (`sign_ins`).
pub(super) const HOME_ONLY: [&str; 33] = [
    // Whole folders: besides the sign-in, their settings can name programs to
    // run and loosen the engine's own permissions.
    ".claude",
    ".codex",
    ".grok",
    ".qwen",
    ".gemini",
    ".copilot",
    // Other tools' tokens.
    ".aws",
    ".azure",
    ".docker",
    ".kube",
    ".npmrc",
    // AI tools.
    ".cursor",
    ".continue",
    ".aider",
    ".aider.conf.yml",
    ".ollama",
    // Cloud, deploy and package registry tools. Maven's and Gradle's folders
    // are mostly downloaded libraries, so only their sign-in files are closed.
    ".fly",
    ".wrangler",
    ".supabase",
    ".pulumi",
    ".terraform.d",
    ".railway",
    ".vercel",
    ".m2/settings.xml",
    ".m2/settings-security.xml",
    ".gradle/gradle.properties",
    ".yarnrc.yml",
    // These can hold registry tokens too: Bundler's and Cargo's own settings,
    // and Gradle's start scripts. A project's own stay open.
    ".bundle/config",
    ".gradle/init.d",
    ".gradle/init.gradle",
    ".gradle/init.gradle.kts",
    ".cargo/config.toml",
    ".cargo/config",
];

/// Below the home folder, and refused in any folder as well, so that a copy of
/// a home folder is covered. No project uses these names for something else.
pub(super) const HOME_AND_COPIES: [&str; 42] = [
    ".ssh",
    ".gnupg",
    ".password-store",
    ".pki",
    // Git's stored credentials, and curl's, which Git also reads.
    ".git-credentials",
    ".git-credential-cache",
    ".netrc",
    // Browser and mail profiles, and Flatpak apps, which may be browsers.
    ".mozilla",
    ".librewolf",
    ".zen",
    ".floorp",
    ".waterfox",
    ".thunderbird",
    ".var/app",
    // Mail.
    ".muttrc",
    ".mutt",
    ".msmtprc",
    ".mbsyncrc",
    ".authinfo",
    ".authinfo.gpg",
    // Chat, sync and file transfer tools, password managers and Git's
    // credential manager. `.filezilla` is where FileZilla used to save.
    ".zoom",
    ".purple",
    ".dropbox",
    ".pcloud",
    ".megaCmd",
    ".ccnet",
    ".filezilla",
    ".op",
    ".gcm",
    // Trilium's notes and its sync secret.
    "trilium-data",
    // Sign-in files.
    ".claude.json",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".terraformrc",
    ".ngrok2",
    ".pgpass",
    ".my.cnf",
    ".mylogin.cnf",
    ".pypirc",
    ".gem/credentials",
    ".gradle/develocity/keys.properties",
    ".gradle/enterprise/keys.properties",
];

/// The sign-in files in folders that a project may have too, refused in any
/// folder.
const COPIED_SIGN_INS: [&str; 21] = [
    ".ollama/id_ed25519",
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
    ".aws/sso",
    ".azure/msal_token_cache.json",
    ".azure/service_principal_entries.json",
    ".fly/config.yml",
    ".supabase/access-token",
    ".wrangler/config/default.toml",
    ".railway/config.json",
    ".pulumi/credentials.json",
    ".terraform.d/credentials.tfrc.json",
];

/// Below `~/.config` and `$XDG_CONFIG_HOME`. An app's whole folder is closed,
/// also where only some of its files hold a sign-in, so that a sign-in in a
/// file nobody listed stays closed too. Omarchy's folder is the desktop's own
/// settings, so only its two sign-in folders are. `configstore` is shared by
/// many tools, so only Firebase's file in it is.
const IN_CONFIG: [&str; 82] = [
    "forgejo",
    "zanmarchy",
    "omarchy/agent-local",
    "omarchy/agents",
    "containers",
    "gh",
    "tea",
    "glab-cli",
    "git",
    "opencode",
    "gcloud",
    "rclone",
    "configstore/firebase-tools.json",
    // Its private key, which pairs a phone with this PC.
    "kdeconnect",
    // Its stream keys.
    "gpu-screen-recorder",
    // Browser profiles.
    "mozilla",
    "chromium",
    "google-chrome",
    "google-chrome-beta",
    "google-chrome-unstable",
    "BraveSoftware",
    "microsoft-edge",
    "vivaldi",
    "opera",
    "net.imput.helium",
    // AI tools and their desktop apps. `anthropic` holds the credentials of
    // Anthropic's command-line tool.
    "Claude",
    "Codex",
    "anthropic",
    "github-copilot",
    "goose",
    "crush",
    // Editors.
    "JetBrains",
    "sublime-text",
    // Git hosts and package registries.
    "hub",
    "composer",
    // Chat and mail.
    "zoomus.conf",
    "nheko",
    "weechat",
    "hexchat",
    "aerc",
    "msmtp",
    "mutt",
    "neomutt",
    "evolution",
    "geary",
    // Password managers.
    "1Password",
    "op",
    "Bitwarden",
    "Bitwarden CLI",
    "keepassxc",
    "gopass",
    "Enpass",
    // Sync, file transfer, cloud and deploy tools.
    "syncthing",
    "Nextcloud",
    "ownCloud",
    "onedrive",
    "Insync",
    "filezilla",
    "doctl",
    "hcloud",
    "netlify",
    "neonctl",
    ".wrangler",
    "stripe",
    "ngrok",
    // Remote desktop, game streaming and broadcasting, with their keys.
    "sunshine",
    "Moonlight Game Streaming Project",
    "remmina",
    "obs-studio",
    // Music players that sign in. Spotify keeps its sign-in here, apart from
    // its browser profile.
    "spotify",
    "cliamp",
    // Electron apps, by name as well, so they are closed before they have
    // written any of `PROFILE_FILES`.
    "discord",
    "Slack",
    "Signal",
    "Element",
    "teams-for-linux",
    "Code",
    "Code - OSS",
    "VSCodium",
    "Cursor",
    "obsidian",
    "GitHub Desktop",
];

/// Below `~/.local/share` and `$XDG_DATA_HOME`. `rook` holds the
/// conversations, the security records, the quarantine and the settings
/// Rook gives OpenCode.
const IN_DATA: [&str; 19] = [
    "rook",
    "keyrings",
    "kwalletd",
    "opencode",
    // RubyGems' API keys.
    "gem/credentials",
    // Apps that keep sign-ins or keys here.
    "TelegramDesktop",
    "data/Mega Limited",
    "trilium-data",
    "Steam",
    "com.vercel.cli",
    "forgejo-cli",
    "gopass",
    "remmina",
    "evolution",
    "geary",
    "Enpass",
    "crush",
    // LocalSend keeps its private key with its settings, under its app name or,
    // in older builds, its program name.
    "org.localsend.localsend_app",
    "localsend_app",
];

/// Places of `IN_DATA` that can hold more files than the look for other names
/// of a secret may walk through. It goes only into the folders given here,
/// which hold the sign-ins, and sees the files directly in the place. The whole
/// place is still closed by name, but a hard link to anything else in it isn't
/// recognized.
const WALKED_IN_PART: [(&str, &[&str]); 1] = [
    // Games, Proton and runtimes fill the rest. `local.vdf` and the `ssfn`
    // files of Steam Guard lie directly in it.
    ("Steam", &["config", "userdata"]),
];

/// Below `~/.local/state` and `$XDG_STATE_HOME`: Omarchy's `claude` and
/// `codex` accounts, and the apply journal's backups.
const IN_STATE: [&str; 3] = [
    "omarchy/agents",
    "zanmarchy",
    // Syncthing's key and API key.
    "syncthing",
];

/// Below `~/.cache` and `$XDG_CACHE_HOME`: pages the browsers kept, and the
/// socket of Git's credential cache.
const IN_CACHE: [&str; 8] = [
    "git/credential",
    "mozilla",
    "chromium",
    "google-chrome",
    "BraveSoftware",
    // Tokens and remembered password databases. Hugging Face's folder is
    // mostly downloaded models, so only its token files are closed.
    "keepassxc",
    "huggingface/token",
    "huggingface/stored_tokens",
];

/// The tables below the XDG folders, each with that folder's usual name, in
/// the order config, data, state, cache.
const BELOW_USUAL: [(&str, &[&str]); 4] = [
    (".config", &IN_CONFIG),
    (".local/share", &IN_DATA),
    (".local/state", &IN_STATE),
    (".cache", &IN_CACHE),
];

/// The names directly in a home folder that are refused under any folder.
pub(super) fn anywhere() -> impl Iterator<Item = &'static str> {
    HOME_AND_COPIES.into_iter().chain(COPIED_SIGN_INS)
}

/// Every run of names that is refused wherever it turns up in a path:
/// `anywhere`, and the places of `BELOW_USUAL`, where a copy of a home folder
/// holds them.
pub(super) fn refused_anywhere() -> impl Iterator<Item = PathBuf> {
    let below = BELOW_USUAL
        .into_iter()
        .flat_map(|(usual, names)| names.iter().map(move |name| Path::new(usual).join(name)));
    anywhere().map(PathBuf::from).chain(below)
}

/// Kernel and runtime folders: other programs' memory, environment and open
/// files, and the sockets of the keyring and of the SSH and GPG agents. Then
/// the memory of crashed programs, and what programs wrote to the log.
pub(super) const SYSTEM: [&str; 6] = [
    "/proc",
    "/sys",
    "/dev",
    "/run",
    "/var/lib/systemd/coredump",
    "/var/log/journal",
];

/// Files a Chromium, Electron or Firefox app keeps in its profile folder. A
/// folder that holds one is such a profile, whatever its name and wherever it
/// lies.
const PROFILE_FILES: [&str; 7] = [
    "Cookies",
    "Network/Cookies",
    "Login Data",
    "Local State",
    "logins.json",
    "key4.db",
    "cookies.sqlite",
];

/// Chromium's local storage, which is a folder, marks one too.
const PROFILE_STORE: &str = "Local Storage/leveldb";

/// Variables that move one of the places above. `GEMINI_CLI_HOME` moves the
/// folder above one, so `Places::from` reads it by itself.
pub(super) const MOVED_BY: [&str; 10] = [
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "GROK_HOME",
    "QWEN_HOME",
    "GNUPGHOME",
    "PASSWORD_STORE_DIR",
    "GH_CONFIG_DIR",
    // Docker's, Azure's and Google Cloud's, which are closed as a whole.
    "DOCKER_CONFIG",
    "AZURE_CONFIG_DIR",
    "CLOUDSDK_CONFIG",
];

/// Variables that move a tool's folder of which only some places are on the
/// list, each with the folder's usual name below the home folder. The same
/// places are closed in the folder such a variable names.
const MOVED_TOOLS: [(&str, &str); 4] = [
    ("CARGO_HOME", ".cargo"),
    ("GRADLE_USER_HOME", ".gradle"),
    ("BUNDLE_USER_HOME", ".bundle"),
    ("HF_HOME", ".cache/huggingface"),
];

/// The engines' settings inside a project, which can name programs to run and
/// loosen an engine's own permissions. Skills, commands and agents can do both
/// too. They can be read, but not written.
pub(super) const ENGINE_SETTINGS: [&str; 7] = [
    "opencode.json",
    "opencode.jsonc",
    ".opencode",
    ".claude",
    ".agents",
    ".mcp.json",
    ".codex",
];

/// The programs Omarchy keeps several accounts for.
const ACCOUNT_PROGRAMS: [&str; 3] = ["claude", "codex", "grok"];

/// Below a data folder: where Rook makes a new folder for each start of an
/// engine. Nothing else of Rook's may be shown to one.
const LAUNCH_FOLDERS: &str = "rook/opencode";

/// An engine whose own sign-in file its sandbox may show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignIn {
    Claude,
    Codex,
}

impl SignIn {
    /// Its name in Omarchy's registry, its usual folder, the variable that
    /// moves that folder, and the file in it.
    fn names(self) -> [&'static str; 4] {
        match self {
            SignIn::Claude => [
                "claude",
                ".claude",
                "CLAUDE_CONFIG_DIR",
                ".credentials.json",
            ],
            SignIn::Codex => ["codex", ".codex", "CODEX_HOME", "auth.json"],
        }
    }
}

/// Where this user's folders are.
#[derive(Clone, Debug)]
pub struct Places {
    home: PathBuf,
    config: Vec<PathBuf>,
    data: Vec<PathBuf>,
    state: Vec<PathBuf>,
    cache: Vec<PathBuf>,
    /// Each place a variable moved, with that variable's name.
    moved: Vec<(&'static str, PathBuf)>,
    /// Each folder of `MOVED_TOOLS` that a variable moved: its usual name, and
    /// where it is.
    tools: Vec<(&'static str, PathBuf)>,
    /// `$GIT_CONFIG_GLOBAL`, which replaces the usual two files.
    git_config: Option<PathBuf>,
}

impl Places {
    /// `var` reads one environment variable, so tests never look at the real
    /// ones.
    pub fn from(var: impl Fn(&str) -> Option<OsString>) -> Result<Places, Refusal> {
        let set = |name: &str| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let home = set("HOME")
            .filter(|home| home.is_absolute())
            .ok_or_else(|| Refusal::new("HOME is not an absolute path".into()))?;
        // The usual folder counts even when the variable names another one.
        let both = |name: &str, usual: &str| {
            let mut folders = vec![home.join(usual)];
            folders.extend(set(name).filter(|p| p.is_absolute()));
            folders
        };
        let absolute = |name: &str| match set(name) {
            Some(path) if !path.is_absolute() => {
                Err(Refusal::new(format!("{name} is not an absolute path")))
            }
            path => Ok(path),
        };
        let mut moved = Vec::new();
        for name in MOVED_BY {
            moved.extend(absolute(name)?.map(|path| (name, path)));
        }
        let gemini = absolute("GEMINI_CLI_HOME")?;
        moved.extend(gemini.map(|home| ("GEMINI_CLI_HOME", home.join(".gemini"))));
        let mut tools = Vec::new();
        for (name, usual) in MOVED_TOOLS {
            tools.extend(absolute(name)?.map(|folder| (usual, folder)));
        }
        Ok(Places {
            tools,
            config: both("XDG_CONFIG_HOME", ".config"),
            data: both("XDG_DATA_HOME", ".local/share"),
            state: both("XDG_STATE_HOME", ".local/state"),
            cache: both("XDG_CACHE_HOME", ".cache"),
            git_config: absolute("GIT_CONFIG_GLOBAL")?,
            moved,
            home,
        })
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Whether `folder`, a real path, is the home folder or holds it, as HOME
    /// names it or where that leads.
    pub fn holds_home(&self, folder: &Path) -> bool {
        let real = fs::canonicalize(&self.home).unwrap_or_else(|_| self.home.clone());
        if self.home.starts_with(folder) || real.starts_with(folder) {
            return true;
        }
        // The same folder under another name, as a bind mount gives it.
        paths::identity(folder).is_some_and(|id| {
            real.ancestors()
                .any(|above| paths::identity(above) == Some(id))
        })
    }

    /// The config folders, the usual one first.
    pub fn config_folders(&self) -> &[PathBuf] {
        &self.config
    }

    /// The data folders, the usual one first.
    pub fn data_folders(&self) -> &[PathBuf] {
        &self.data
    }

    /// The state folders, the usual one first.
    pub fn state_folders(&self) -> &[PathBuf] {
        &self.state
    }

    /// The folders Git's user-wide settings may be in, and the files.
    pub fn git_folders(&self) -> Vec<PathBuf> {
        self.config.iter().map(|dir| dir.join("git")).collect()
    }

    pub fn git_configs(&self) -> Vec<PathBuf> {
        let mut files = vec![
            PathBuf::from("/etc/gitconfig"),
            self.home.join(".gitconfig"),
        ];
        files.extend(self.git_folders().iter().map(|dir| dir.join("config")));
        files.extend(self.git_config.clone());
        files
    }

    /// Every place on the list, by name.
    pub fn denied(&self) -> Result<Vec<PathBuf>, Refusal> {
        let in_home = HOME_ONLY.into_iter().chain(HOME_AND_COPIES);
        let mut all: Vec<PathBuf> = in_home.map(|name| self.home.join(name)).collect();
        // The XDG folders, in the order of `BELOW_USUAL`.
        let xdg = [&self.config, &self.data, &self.state, &self.cache];
        for (folders, (_, names)) in xdg.into_iter().zip(BELOW_USUAL) {
            for folder in folders {
                all.extend(names.iter().map(|name| folder.join(name)));
            }
        }
        for (usual, folder) in &self.tools {
            let usual = self.home.join(usual);
            let inside = all
                .iter()
                .filter_map(|place| place.strip_prefix(&usual).ok());
            let there: Vec<PathBuf> = inside.map(|place| folder.join(place)).collect();
            all.extend(there);
        }
        all.extend(self.moved.iter().map(|(_, path)| path.clone()));
        for program in ACCOUNT_PROGRAMS {
            all.extend(self.account_homes(program)?);
        }
        Ok(all)
    }

    /// The places of `WALKED_IN_PART` by name, each with the folders the look
    /// enters.
    fn walked_in_part(&self) -> HashMap<PathBuf, &'static [&'static str]> {
        let below = |data: &PathBuf| WALKED_IN_PART.map(|(name, parts)| (data.join(name), parts));
        self.data.iter().flat_map(below).collect()
    }

    /// The config folders of a program's extra Omarchy accounts, which a
    /// registry file names. A registry Rook can't read could name any folder,
    /// so that refuses everything.
    fn account_homes(&self, program: &str) -> Result<Vec<PathBuf>, Refusal> {
        let mut homes = Vec::new();
        for state in &self.state {
            let file = state.join(format!("omarchy/agents/accounts/{program}.json"));
            let Some(text) = paths::read_small(&file)? else {
                continue;
            };
            let odd = || Refusal::new(format!("Rook can't read the accounts in {file:?}"));
            let registry: Value = serde_json::from_str(&text).map_err(|_| odd())?;
            for account in registry["accounts"].as_array().ok_or_else(odd)? {
                match &account["home"] {
                    Value::Null => {}
                    Value::String(home) if home.is_empty() => {}
                    Value::String(home) if home.starts_with('/') => homes.push(home.into()),
                    _ => return Err(odd()),
                }
            }
        }
        Ok(homes)
    }

    /// The sign-in file `engine` keeps in its config folder `home`. Only a
    /// folder known to be that engine's counts, so that an adapter's mistake
    /// can't open another place on the list.
    pub fn sign_in_file(&self, engine: SignIn, home: &Path) -> Result<PathBuf, Refusal> {
        let [program, usual, variable, file] = engine.names();
        let mut homes = vec![self.home.join(usual)];
        let moved = self.moved.iter().filter(|(name, _)| *name == variable);
        homes.extend(moved.map(|(_, path)| path.clone()));
        // Where Omarchy keeps the first account while another one is in use.
        let primary = format!("omarchy/agents/accounts/{program}/.primary");
        homes.extend(self.state.iter().map(|state| state.join(&primary)));
        homes.extend(self.account_homes(program)?);
        if !homes.iter().any(|known| known == home) {
            return Err(Refusal::new(format!(
                "{home:?} is not a folder Rook knows as {program}'s own"
            )));
        }
        Ok(home.join(file))
    }

    /// Whether the real path `folder` is one Rook made for one engine start.
    pub fn is_launch_folder(&self, folder: &Path) -> bool {
        let all = self.data.iter().map(|data| data.join(LAUNCH_FOLDERS));
        all.filter_map(|all| fs::canonicalize(all).ok())
            .any(|all| folder.parent() == Some(all.as_path()))
    }
}

/// The deny list as it stands right now, with every link followed. Built
/// anew for each check, since a link may have moved since the last one.
pub struct Secrets {
    names: Vec<PathBuf>,
    /// `names` and `SYSTEM` by their folded names. A set, since every entry of
    /// a search is looked up in it.
    closed: HashSet<Vec<String>>,
    /// What is refused under any folder.
    anywhere: Runs,
    ids: HashSet<Id>,
    /// A refusal names the folder that makes a path a profile only if that
    /// folder lies in this one.
    pub named_in: Option<PathBuf>,
    /// The home folder, as named and as it really is.
    homes: [PathBuf; 2],
    /// Those of `names` that the look for other names walks through.
    walked: Vec<PathBuf>,
    /// The folders it walks only in part, with the folders in them it enters.
    partly: HashMap<PathBuf, &'static [&'static str]>,
    /// The files in those places, looked for at most once.
    linked: OnceLock<Result<HashSet<Id>, Refusal>>,
    /// What is left for the tool call this list is for.
    pub budget: Budget,
}

impl Secrets {
    /// `more` holds places found elsewhere, such as in Git's settings.
    pub fn now(places: &Places, more: Vec<PathBuf>, budget: Budget) -> Result<Secrets, Refusal> {
        let mut names = Vec::new();
        let mut ids = HashSet::new();
        let in_part = places.walked_in_part();
        let mut partly = HashMap::new();
        // Closed by name like the rest, but not walked through.
        let mut aside = Vec::new();
        for named in places.denied()?.into_iter().chain(more) {
            let parts = in_part.get(&named).copied();
            match paths::resolve(&named) {
                Ok(found) => {
                    if let Some(parts) = parts {
                        // The walk comes to the real name first.
                        partly.insert(found.real.clone(), parts);
                    }
                    if let Some(node) = &found.node {
                        ids.insert(node.id);
                        if node.is_dir {
                            for (link, target) in linked_inside(&found.real)? {
                                // The folder holds only the link, so a hard link
                                // to the target is known by its identity.
                                ids.extend(fs::metadata(&target).ok().map(|meta| Id::of(&meta)));
                                match parts {
                                    Some(parts) if !is_one_of(&link, parts) => aside.push(target),
                                    _ => names.push(target),
                                }
                            }
                        }
                    }
                    if found.real != named {
                        names.push(found.real);
                    }
                }
                // Nothing is there yet, but an engine could make what the link
                // names. The place's own name stays refused in any case.
                Err(Lost::Dangling) => names.extend(paths::follow(&named).unwrap_or_default()),
                // A place linked to the null device keeps no file.
                Err(Lost::Unclear(_)) if paths::is_null_device(&named) => {}
                Err(lost) => return Err(lost.refusal(&named)),
            }
            names.push(named);
        }
        let walked = names.clone();
        names.extend(aside);
        let system = SYSTEM.iter().map(Path::new);
        let closed = names.iter().map(PathBuf::as_path).chain(system);
        let home = places.home().to_path_buf();
        let real_home = fs::canonicalize(&home).unwrap_or_else(|_| home.clone());
        Ok(Secrets {
            closed: closed.map(paths::folded_names).collect(),
            anywhere: Runs::new(refused_anywhere()),
            homes: [home, real_home],
            names,
            walked,
            partly,
            ids,
            named_in: None,
            linked: OnceLock::new(),
            budget,
        })
    }

    /// Refuses a followed path that is on the list: by the name it was given,
    /// by its real one, by identity, or as another name of a secret file.
    pub fn refuse(&self, named: &Path, found: &Found) -> Result<(), Refusal> {
        self.refuse_name(named)?;
        self.refuse_name(&found.real)?;
        self.refuse_ids(&found.real, &paths::ids_above(&found.real)?)?;
        self.refuse_profile(named)?;
        self.refuse_profile(&found.real)?;
        match &found.node {
            Some(node) if !node.is_dir && node.links > 1 => {
                self.refuse_linked(&found.real, node.id)
            }
            _ => Ok(()),
        }
    }

    /// The same for an entry met on a walk, without following it: the folders
    /// above it were checked on the way.
    pub fn refuse_entry(&self, path: &Path, meta: &Metadata) -> Result<(), Refusal> {
        self.refuse_name(path)?;
        self.refuse_ids(path, &[Id::of(meta)])?;
        if meta.is_dir() {
            self.refuse_profile_at(path, path)?;
        }
        if has_other_names(meta) {
            self.refuse_linked(path, Id::of(meta))?;
        }
        Ok(())
    }

    /// Every place on the list by its full name, as named and as it really is,
    /// whether it exists or not.
    pub fn names(&self) -> &[PathBuf] {
        &self.names
    }

    /// Whether an entry met on a walk is on the list. An error if Rook can't
    /// tell, unlike `refuse_entry`, which only has to refuse then.
    pub fn holds(&self, path: &Path, meta: &Metadata) -> Result<bool, Refusal> {
        let id = Id::of(meta);
        if self.refuse_name(path).is_err() || self.ids.contains(&id) {
            return Ok(true);
        }
        if meta.is_dir() && self.marker_in(path).is_some() {
            return Ok(true);
        }
        if !has_other_names(meta) {
            return Ok(false);
        }
        let linked = self.linked.get_or_init(|| self.find_linked(&|| false));
        let linked = linked.as_ref().map_err(Refusal::clone)?;
        Ok(linked.contains(&id))
    }

    /// Refuses a path that is in an app's profile folder, or is one. It looks
    /// now, so a profile made since a sandbox was built counts as well.
    fn refuse_profile(&self, path: &Path) -> Result<(), Refusal> {
        let mut folders = path.ancestors();
        folders.try_for_each(|folder| self.refuse_profile_at(folder, path))
    }

    /// Refuses `path` if `folder`, which is it or lies above it, is a profile.
    /// The owner is told which file makes it one, as far as `named_in` allows,
    /// and what to do if it isn't.
    fn refuse_profile_at(&self, folder: &Path, path: &Path) -> Result<(), Refusal> {
        let Some(marker) = self.marker_in(folder) else {
            return Ok(());
        };
        let why = format!(
            "{path:?} is in a folder where an app keeps its sign-ins, which no engine may use"
        );
        let shown = self
            .named_in
            .as_ref()
            .is_some_and(|within| folder.starts_with(within));
        Err(Refusal::new(match shown {
            true => format!(
                "{why}: Rook treats {folder:?} as an app's profile because it holds \
                 {marker:?}. If it isn't one, you can move or rename {marker:?}."
            ),
            false => why,
        }))
    }

    /// The file or folder that makes `folder` an app's profile, if one does.
    /// The home folder and those above it never count: one stray file would
    /// close everything.
    fn marker_in(&self, folder: &Path) -> Option<&'static str> {
        if self.homes.iter().any(|home| home.starts_with(folder)) {
            return None;
        }
        let is_there = |name: &&str| {
            let file = folder.join(name).symlink_metadata();
            file.is_ok_and(|meta| !meta.is_dir())
        };
        let file = PROFILE_FILES.into_iter().find(is_there);
        let store = || folder.join(PROFILE_STORE).is_dir().then_some(PROFILE_STORE);
        file.or_else(store)
    }

    /// Refuses a path by its names alone. It looks at nothing on the disk.
    pub fn refuse_name(&self, path: &Path) -> Result<(), Refusal> {
        let names = paths::folded_names(path);
        // Whether the path starts with the names of a place on the list.
        let listed = (0..=names.len()).any(|upto| self.closed.contains(&names[..upto]));
        if listed || self.anywhere.in_names(&names) {
            return Err(denied(path));
        }
        Ok(())
    }

    fn refuse_ids(&self, path: &Path, ids: &[Id]) -> Result<(), Refusal> {
        if ids.iter().any(|id| self.ids.contains(id)) {
            return Err(denied(path));
        }
        Ok(())
    }

    /// Refuses a file with several names when one of them is a secret's.
    fn refuse_linked(&self, path: &Path, id: Id) -> Result<(), Refusal> {
        let linked = self.linked.get_or_init(|| self.find_linked(&|| false));
        match linked {
            Ok(linked) if linked.contains(&id) => Err(denied(path)),
            Ok(_) => Ok(()),
            Err(refusal) => Err(refusal.clone()),
        }
    }

    /// What to do about a limit that is passed.
    pub fn way_out(&self) -> &'static str {
        self.budget.way_out()
    }

    /// Finds the other names of secret files ahead of `holds`, if `meta` needs
    /// them, so that a look nothing waits for stops there too.
    pub fn seek_linked(&self, meta: &Metadata, ended: &dyn Fn() -> bool) {
        if has_other_names(meta) {
            self.linked.get_or_init(|| self.find_linked(ended));
        }
    }

    fn find_linked(&self, ended: &dyn Fn() -> bool) -> Result<HashSet<Id>, Refusal> {
        let mut linked = HashSet::new();
        // The list often names one folder twice, or a folder and one in it.
        let mut entered = HashSet::new();
        let mut seen = 0;
        for root in &self.walked {
            // A secret that is one file is known by its own identity already.
            let folder = fs::metadata(root).ok().filter(Metadata::is_dir);
            if !folder.is_some_and(|meta| entered.insert(Id::of(&meta))) {
                continue;
            }
            paths::walk(root, &self.budget.private, &mut |path, meta| {
                still_wanted(&mut seen, ended)?;
                if meta.is_dir() {
                    let enter = self.enters(path) && entered.insert(Id::of(meta));
                    return Ok(enter.then(|| path.to_path_buf()));
                }
                linked.insert(Id::of(meta));
                Ok(None)
            })?;
        }
        Ok(linked)
    }

    /// Whether the look for other names goes into the folder `path`.
    fn enters(&self, path: &Path) -> bool {
        let parts = path.parent().and_then(|above| self.partly.get(above));
        parts.is_none_or(|parts| is_one_of(path, parts))
    }
}

/// Whether an entry is a file with more names than one, so that judging it
/// takes the search for the other names of secret files.
pub fn has_other_names(meta: &Metadata) -> bool {
    meta.is_file() && meta.nlink() > 1
}

/// Whether the last name of `path` is one of `names`.
fn is_one_of(path: &Path, names: &[&str]) -> bool {
    names.iter().any(|name| path.ends_with(name))
}

/// The links directly inside a private folder, each with where it leads.
/// Dotfiles are often kept elsewhere and linked in one by one, and the file
/// there is the secret. What Rook can't open or follow here, the engine can't
/// either, and its name below the folder stays refused, so it doesn't stop
/// every call.
fn linked_inside(folder: &Path) -> Result<Vec<(PathBuf, PathBuf)>, Refusal> {
    let links = match paths::links_in(folder) {
        Ok(links) => links,
        Err(e) if e.kind() == ErrorKind::PermissionDenied => return Ok(Vec::new()),
        Err(e) => return Err(paths::unreadable(folder, &e)),
    };
    let mut all = Vec::new();
    for link in links {
        // A link to the null device is how a file is thrown away, such as
        // `known_hosts`. Listed, it would be hidden, and every sandbox has it.
        let targets = paths::follow(&link).unwrap_or_default();
        let kept = targets
            .into_iter()
            .filter(|path| !paths::is_null_device(path));
        all.extend(kept.map(|target| (link.clone(), target)));
    }
    Ok(all)
}

/// The engines' settings around some paths, with their links followed: a
/// project's `.claude/skills` is often a link to a folder beside it.
pub struct EngineSettings(Vec<PathBuf>);

impl EngineSettings {
    /// Finds them in every folder that holds one of `named`.
    pub fn around(named: &[&Path]) -> Result<EngineSettings, Refusal> {
        let folders: HashSet<&Path> = named.iter().flat_map(|path| path.ancestors()).collect();
        let missing = [ErrorKind::NotFound, ErrorKind::NotADirectory];
        let mut all = Vec::new();
        for folder in folders {
            for name in ENGINE_SETTINGS {
                let path = folder.join(name);
                match path.symlink_metadata() {
                    Ok(meta) if meta.is_symlink() && !path.exists() => {
                        all.extend(settings_link(&path)?);
                    }
                    Ok(_) => all.extend(paths::with_links(&path, &settings_link)?),
                    Err(e) if missing.contains(&e.kind()) => {}
                    Err(e) => return Err(paths::unreadable(&path, &e)),
                }
            }
        }
        Ok(EngineSettings(all))
    }

    /// Every place found, also a missing one that a link leads to.
    pub fn found(&self) -> impl Iterator<Item = &PathBuf> {
        self.0.iter()
    }

    /// Refuses a write to an engine's settings, by name also in any folder.
    pub fn refuse_write(&self, path: &Path) -> Result<(), Refusal> {
        static NAMES: LazyLock<Runs> = LazyLock::new(|| Runs::new(ENGINE_SETTINGS));
        let linked = self.0.iter().any(|root| paths::is_under(path, root));
        if linked || NAMES.holds(path) {
            return Err(Refusal::new(format!(
                "{path:?} holds an engine's settings, which engines may not write"
            )));
        }
        Ok(())
    }
}

/// What a link in settings leads to. A loop closes nothing: no program can
/// open it either, and its own name stays refused.
pub fn settings_link(link: &Path) -> Result<Vec<PathBuf>, Refusal> {
    if paths::is_loop(link) {
        return Ok(Vec::new());
    }
    paths::follow(link)
}

/// Runs of names, such as `.config/gh`, to look for anywhere in a path,
/// whatever its letter case. They are kept by their first name, so that a path
/// costs a few lookups however long the list is: every entry of a search is
/// checked.
pub struct Runs {
    firsts: HashSet<String>,
    all: HashSet<Vec<String>>,
    longest: usize,
}

impl Runs {
    pub fn new(runs: impl IntoIterator<Item = impl AsRef<Path>>) -> Runs {
        let names = runs
            .into_iter()
            .map(|run| paths::folded_names(run.as_ref()));
        let all: HashSet<Vec<String>> = names.collect();
        Runs {
            firsts: all.iter().filter_map(|run| run.first().cloned()).collect(),
            longest: all.iter().map(Vec::len).max().unwrap_or(0),
            all,
        }
    }

    /// Whether one of them lies anywhere in `path`.
    pub fn holds(&self, path: &Path) -> bool {
        self.in_names(&paths::folded_names(path))
    }

    /// The same for a path already taken apart.
    pub(super) fn in_names(&self, names: &[String]) -> bool {
        let starts = |from: &usize| self.firsts.contains(&names[*from]);
        (0..names.len()).filter(starts).any(|from| {
            let upto = names.len().min(from + self.longest);
            (from..upto).any(|to| self.all.contains(&names[from..=to]))
        })
    }
}

fn denied(path: &Path) -> Refusal {
    Refusal::new(format!(
        "{path:?} is on Rook's list of private places, which no engine may use"
    ))
}
