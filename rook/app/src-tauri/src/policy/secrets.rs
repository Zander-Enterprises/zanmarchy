//! The deny list: the places no engine may read or write, in any mode and
//! whatever the owner approves. See docs/rook-engines.md.

use std::cell::OnceCell;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, Metadata};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::Refusal;
use super::paths::{self, Budget, Found, Id, Lost};
use super::view::still_wanted;

/// Below the home folder.
const IN_HOME: [&str; 26] = [
    ".ssh",
    ".gnupg",
    ".password-store",
    ".pki",
    // Git's stored credentials, and curl's, which Git also reads.
    ".git-credentials",
    ".git-credential-cache",
    ".netrc",
    // Whole folders: besides the sign-in, their settings can name programs to
    // run and loosen the engine's own permissions.
    ".claude",
    ".claude.json",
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
    ".cargo/credentials",
    ".cargo/credentials.toml",
    // Browser profiles, and Flatpak apps, which may be browsers.
    ".mozilla",
    ".librewolf",
    ".zen",
    ".var/app",
    ".thunderbird",
];

/// Below `~/.config` and `$XDG_CONFIG_HOME`.
const IN_CONFIG: [&str; 22] = [
    "forgejo",
    "zanmarchy",
    "omarchy/agent-local",
    "omarchy/agents",
    "containers/auth.json",
    "gh",
    "tea",
    "glab-cli",
    "git/credentials",
    "opencode",
    "gcloud",
    "rclone",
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
];

/// Below `~/.local/share` and `$XDG_DATA_HOME`. `rook` holds the
/// conversations, the security records, the quarantine and the settings
/// Rook gives OpenCode.
const IN_DATA: [&str; 4] = ["rook", "keyrings", "kwalletd", "opencode"];

/// Below `~/.local/state` and `$XDG_STATE_HOME`: Omarchy's `claude` and
/// `codex` accounts, and the apply journal's backups.
const IN_STATE: [&str; 2] = ["omarchy/agents", "zanmarchy"];

/// Below `~/.cache` and `$XDG_CACHE_HOME`: pages the browsers kept, and the
/// socket of Git's credential cache.
const IN_CACHE: [&str; 5] = [
    "git/credential",
    "mozilla",
    "chromium",
    "google-chrome",
    "BraveSoftware",
];

/// Refused under any folder, so a backup or a snapshot of a home folder is
/// covered too. Only names that a project doesn't use for something else: a
/// project's own `.claude` or `.npmrc` must stay readable.
pub(super) const ANYWHERE: [&str; 42] = [
    ".ssh",
    ".gnupg",
    ".password-store",
    ".pki",
    ".git-credentials",
    ".git-credential-cache",
    ".netrc",
    ".mozilla",
    ".librewolf",
    ".thunderbird",
    ".var/app",
    // The sign-in files of the engines and of other tools.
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
    ".config/forgejo",
    ".config/zanmarchy",
    ".config/omarchy/agent-local",
    ".config/gcloud",
    ".config/rclone",
    ".config/gh",
    ".config/tea",
    ".config/glab-cli",
    ".config/git/credentials",
    ".config/containers/auth.json",
    ".config/chromium",
    ".config/google-chrome",
    ".config/BraveSoftware",
    ".local/share/rook",
    ".local/share/keyrings",
    ".local/share/opencode/auth.json",
    ".local/state/omarchy/agents",
];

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

/// Variables that move one of the places above. `GEMINI_CLI_HOME` moves the
/// folder above one, so `Places::from` reads it by itself.
pub(super) const MOVED_BY: [&str; 7] = [
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "GROK_HOME",
    "QWEN_HOME",
    "GNUPGHOME",
    "PASSWORD_STORE_DIR",
    "GH_CONFIG_DIR",
];

/// The engines' settings inside a project, which can name programs to run and
/// loosen an engine's own permissions. Skills, commands and agents can do both
/// too. They can be read, but not written.
const ENGINE_SETTINGS: [&str; 7] = [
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
        Ok(Places {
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
        let mut all: Vec<PathBuf> = IN_HOME.iter().map(|name| self.home.join(name)).collect();
        let tables: [(&[PathBuf], &[&str]); 4] = [
            (&self.config, &IN_CONFIG),
            (&self.data, &IN_DATA),
            (&self.state, &IN_STATE),
            (&self.cache, &IN_CACHE),
        ];
        for (folders, names) in tables {
            for folder in folders {
                all.extend(names.iter().map(|name| folder.join(name)));
            }
        }
        all.extend(self.moved.iter().map(|(_, path)| path.clone()));
        for program in ACCOUNT_PROGRAMS {
            all.extend(self.account_homes(program)?);
        }
        Ok(all)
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
    /// `names` and `SYSTEM`, then `ANYWHERE`, split and folded once: a search
    /// compares every file it meets with them.
    closed: Vec<Vec<String>>,
    anywhere: Vec<Vec<String>>,
    ids: HashSet<Id>,
    /// The files in those places, looked for at most once.
    linked: OnceCell<Result<HashSet<Id>, Refusal>>,
    /// What is left for the tool call this list is for.
    pub budget: Budget,
}

impl Secrets {
    /// `more` holds places found elsewhere, such as in Git's settings.
    pub fn now(places: &Places, more: Vec<PathBuf>, budget: Budget) -> Result<Secrets, Refusal> {
        let mut names = Vec::new();
        let mut ids = HashSet::new();
        for named in places.denied()?.into_iter().chain(more) {
            match paths::resolve(&named) {
                Ok(found) => {
                    if let Some(node) = &found.node {
                        ids.insert(node.id);
                        if node.is_dir {
                            let targets = linked_inside(&found.real)?;
                            // The folder holds only the link, so a hard link to
                            // the target is known by the target's identity.
                            let known = targets.iter().filter_map(|path| fs::metadata(path).ok());
                            ids.extend(known.map(|meta| Id::of(&meta)));
                            names.extend(targets);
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
        let system = SYSTEM.iter().map(Path::new);
        let closed = names.iter().map(PathBuf::as_path).chain(system);
        Ok(Secrets {
            closed: closed.map(paths::folded_names).collect(),
            anywhere: folded(&ANYWHERE),
            names,
            ids,
            linked: OnceCell::new(),
            budget,
        })
    }

    /// Refuses a followed path that is on the list: by the name it was given,
    /// by its real one, by identity, or as another name of a secret file.
    pub fn refuse(&self, named: &Path, found: &Found) -> Result<(), Refusal> {
        self.refuse_name(named)?;
        self.refuse_name(&found.real)?;
        self.refuse_ids(&found.real, &paths::ids_above(&found.real)?)?;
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
        if meta.is_file() && meta.nlink() > 1 {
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
        if !meta.is_file() || meta.nlink() < 2 {
            return Ok(false);
        }
        let linked = self.linked.get_or_init(|| self.find_linked(&|| false));
        let linked = linked.as_ref().map_err(Refusal::clone)?;
        Ok(linked.contains(&id))
    }

    fn refuse_name(&self, path: &Path) -> Result<(), Refusal> {
        let names = paths::folded_names(path);
        let listed = self.closed.iter().any(|root| names.starts_with(root));
        if listed || holds_run(&names, &self.anywhere) {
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
        self.budget.searched.way_out()
    }

    /// Finds the other names of secret files ahead of `holds`, if `meta` needs
    /// them, so that a look nothing waits for stops there too.
    pub fn seek_linked(&self, meta: &Metadata, ended: &dyn Fn() -> bool) {
        if meta.is_file() && meta.nlink() > 1 {
            self.linked.get_or_init(|| self.find_linked(ended));
        }
    }

    fn find_linked(&self, ended: &dyn Fn() -> bool) -> Result<HashSet<Id>, Refusal> {
        let mut linked = HashSet::new();
        // The list often names one folder twice, or a folder and one in it.
        let mut entered = HashSet::new();
        let mut seen = 0;
        for root in &self.names {
            // A secret that is one file is known by its own identity already.
            let folder = fs::metadata(root).ok().filter(Metadata::is_dir);
            if !folder.is_some_and(|meta| entered.insert(Id::of(&meta))) {
                continue;
            }
            paths::walk(root, &self.budget.private, &mut |path, meta| {
                still_wanted(&mut seen, ended)?;
                if meta.is_dir() {
                    return Ok(entered.insert(Id::of(meta)).then(|| path.to_path_buf()));
                }
                linked.insert(Id::of(meta));
                Ok(None)
            })?;
        }
        Ok(linked)
    }
}

/// Where the links directly inside a private folder lead. Dotfiles are often
/// kept elsewhere and linked in one by one, and the file there is the secret.
/// What Rook can't open or follow here, the engine can't either, and its name
/// below the folder stays refused, so it doesn't stop every call.
fn linked_inside(folder: &Path) -> Result<Vec<PathBuf>, Refusal> {
    let links = match paths::links_in(folder) {
        Ok(links) => links,
        Err(e) if e.kind() == ErrorKind::PermissionDenied => return Ok(Vec::new()),
        Err(e) => return Err(paths::unreadable(folder, &e)),
    };
    let targets = links.iter().filter_map(|link| paths::follow(link).ok());
    // A link to the null device is how a file is thrown away, such as
    // `known_hosts`. Listed, it would be hidden, and every sandbox has it.
    let targets = targets
        .flatten()
        .filter(|path| !paths::is_null_device(path));
    Ok(targets.collect())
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
        let linked = self.0.iter().any(|root| paths::is_under(path, root));
        if linked || holds_name(path, &ENGINE_SETTINGS) {
            return Err(Refusal::new(format!(
                "{path:?} holds an engine's settings, which engines may not write"
            )));
        }
        Ok(())
    }
}

/// What a link in an engine's settings leads to. A loop closes nothing: the
/// engine can't open it either, and its own name stays refused.
pub fn settings_link(link: &Path) -> Result<Vec<PathBuf>, Refusal> {
    if paths::is_loop(link) {
        return Ok(Vec::new());
    }
    paths::follow(link)
}

/// Whether one of `wanted`, each one or more names long, is a run of names
/// anywhere in `path`, whatever the letter case.
pub fn holds_name(path: &Path, wanted: &[&str]) -> bool {
    holds_run(&paths::folded_names(path), &folded(wanted))
}

fn holds_run(names: &[String], wanted: &[Vec<String>]) -> bool {
    let holds = |entry: &Vec<String>| names.windows(entry.len()).any(|run| run == entry);
    wanted.iter().any(holds)
}

fn folded(entries: &[&str]) -> Vec<Vec<String>> {
    let names = |entry: &&str| paths::folded_names(Path::new(entry));
    entries.iter().map(names).collect()
}

fn denied(path: &Path) -> Refusal {
    Refusal::new(format!(
        "{path:?} is on Rook's list of private places, which no engine may use"
    ))
}
