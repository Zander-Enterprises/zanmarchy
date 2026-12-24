//! The files that could stop the desktop from logging in: no engine changes one
//! until both login checks of #59 exist. See docs/rook-engines.md.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use super::Refusal;
use super::paths::{self, Entries, Id, Lost};
use super::secrets::{Places, Runs, settings_link};

/// The system's own folders, which hold SDDM, PAM, the kernel, what starts it
/// and the graphics driver.
const SYSTEM: [&str; 4] = ["/boot", "/efi", "/etc", "/usr"];

/// In a home folder: what a login shell reads, and PAM's own file.
const IN_HOME: [&str; 12] = [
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
];

/// The login folders in a config folder, and in a data or state folder. These
/// names say where to look for links, and what a copy of a login folder is.
const IN_CONFIG: [&str; 8] = [
    "bash",
    "environment.d",
    "fish",
    "hypr",
    "omarchy",
    "systemd",
    "uwsm",
    "zsh",
];
const IN_DATA: [&str; 4] = ["omarchy", "systemd", "uwsm", "wayland-sessions"];

/// Folders inside login folders that are often links of their own, so each is
/// looked through as a place too.
const INSIDE: [&str; 4] = [
    "omarchy/hooks",
    "omarchy/themes",
    "systemd/user",
    "uwsm/env.d",
];

/// Zanmarchy's own scripts, which run at login.
const SCRIPTS: &str = ".local/lib/zanmarchy";

/// The most entries Rook walks through to find the links in all login folders.
/// A theme cloned into a settings folder is what can bring thousands.
const ENTRY_LIMIT: usize = 50_000;

/// Where a home folder keeps what the login folders' names lie in.
const BASES: [&str; 4] = [".config", ".local/share", ".local/state", ".local/lib"];

/// What a copy of a login file is called in a dotfiles folder, anywhere below a
/// chat's folder: a home file's name, or a login folder's name below a base.
static COPIES: LazyLock<Runs> = LazyLock::new(|| {
    let scripts = Path::new(SCRIPTS).file_name();
    let names = IN_CONFIG.iter().chain(&IN_DATA).map(OsStr::new);
    let names: Vec<&OsStr> = names.chain(scripts).collect();
    let pairs = BASES
        .iter()
        .flat_map(|base| names.iter().map(|name| Path::new(base).join(name)));
    Runs::new(IN_HOME.iter().map(PathBuf::from).chain(pairs))
});

/// The system folders, the settings folders as a whole, what login places link
/// to, and the repository around that.
pub struct LoginFiles {
    /// Folders and files, with their links followed.
    paths: Vec<PathBuf>,
    /// Those that exist, so that a second way to one, such as a bind mount, is
    /// known too.
    ids: HashSet<Id>,
}

impl LoginFiles {
    pub fn now(places: &Places) -> Result<LoginFiles, Refusal> {
        let mut paths = SYSTEM.map(PathBuf::from).to_vec();
        for (usual, folder) in closed_folders(places) {
            let targets =
                leads_to(&folder).and_then(|targets| short_of_home(places, &folder, targets));
            paths.extend(targets.map_err(|why| stops_every_change(&usual, why))?);
        }
        let way_out = "Move what a login doesn't need out of the login folders";
        let budget = Entries::new(ENTRY_LIMIT, Some(way_out));
        let mut entered = HashSet::new();
        let accounts = account_folders(places);
        for (usual, place) in login_places(places) {
            let targets = targets_of(places, &place, &budget, &mut entered, &accounts)
                .map_err(|why| stops_every_change(&usual, why))?;
            for target in targets {
                // Reached by a link: the whole dotfiles folder it is in counts.
                if target != place {
                    paths.extend(repository_of(places, &target));
                }
                paths.push(target);
            }
        }
        let there = paths.iter().filter_map(|path| fs::metadata(path).ok());
        let ids = there.map(|meta| Id::of(&meta)).collect();
        Ok(LoginFiles { paths, ids })
    }

    /// Whether a change to the real path `file`, by a chat in `folder`, could
    /// stop a login.
    pub fn holds(&self, folder: &Path, file: &Path) -> Result<bool, Refusal> {
        let below = file.strip_prefix(folder).unwrap_or(file);
        let listed =
            COPIES.holds(below) || self.paths.iter().any(|root| paths::is_under(file, root));
        Ok(listed
            || paths::ids_above(file)?
                .iter()
                .any(|id| self.ids.contains(id)))
    }
}

/// Each kind of XDG folder that a login reads: its usual name, where it is, and
/// the login folders in it.
fn xdg_folders(places: &Places) -> [(&'static str, &[PathBuf], &'static [&'static str]); 3] {
    [
        ("~/.config", places.config_folders(), &IN_CONFIG),
        ("~/.local/share", places.data_folders(), &IN_DATA),
        ("~/.local/state", places.state_folders(), &IN_DATA),
    ]
}

/// The folders closed as a whole, each with its usual name: `~/.local`, and the
/// config, data and state folders, moved ones too.
fn closed_folders(places: &Places) -> Vec<(String, PathBuf)> {
    let mut all = vec![("~/.local".to_string(), places.home().join(".local"))];
    for (usual, folders, _) in xdg_folders(places) {
        let named = folders
            .iter()
            .map(|folder| (usual.to_string(), folder.clone()));
        all.extend(named);
    }
    all
}

/// Where links are looked for, each with the usual name of its place.
fn login_places(places: &Places) -> Vec<(String, PathBuf)> {
    let in_home = IN_HOME.into_iter().chain([SCRIPTS]);
    let mut all: Vec<(String, PathBuf)> = in_home
        .map(|name| (format!("~/{name}"), places.home().join(name)))
        .collect();
    for (usual, folders, names) in xdg_folders(places) {
        for folder in folders {
            let below = names
                .iter()
                .chain(&INSIDE)
                .map(|name| (format!("{usual}/{name}"), folder.join(name)));
            all.extend(below);
        }
    }
    all
}

/// Omarchy's Claude and Codex account folders, inside the `omarchy` folders of
/// settings and state. They are private places, and a login reads none of them.
fn account_folders(places: &Places) -> HashSet<Id> {
    let holding = places.config_folders().iter().chain(places.state_folders());
    holding
        .filter_map(|folder| paths::identity(&folder.join("omarchy/agents")))
        .collect()
}

/// Where `place` leads, and where the links at every depth below it lead.
/// Linked folders aren't entered, nor `.git`, nor `accounts`, nor a folder
/// entered before.
fn targets_of(
    places: &Places,
    place: &Path,
    budget: &Entries,
    entered: &mut HashSet<PathBuf>,
    accounts: &HashSet<Id>,
) -> Result<Vec<PathBuf>, Refusal> {
    let mut targets = short_of_home(places, place, leads_to(place)?)?;
    for folder in targets.clone() {
        if !folder.is_dir() || !entered.insert(folder.clone()) {
            continue;
        }
        paths::walk(&folder, budget, &mut |path, meta| {
            if meta.is_symlink() {
                targets.extend(short_of_home(places, path, settings_link(path)?)?);
                return Ok(None);
            }
            let enter = meta.is_dir()
                && !path.ends_with(".git")
                && !accounts.contains(&Id::of(meta))
                && entered.insert(path.to_path_buf());
            Ok(enter.then(|| path.to_path_buf()))
        })?;
    }
    Ok(targets)
}

/// What `link` leads to, unless that holds the home folder: every file in it
/// would then count as a login file, so the link is reported instead.
fn short_of_home(
    places: &Places,
    link: &Path,
    targets: Vec<PathBuf>,
) -> Result<Vec<PathBuf>, Refusal> {
    if targets.iter().any(|target| places.holds_home(target)) {
        return Err(Refusal::new(format!(
            "{link:?} leads to a folder that holds the home folder"
        )));
    }
    Ok(targets)
}

/// Where `place`, or a folder on the way to it, leads. A place that isn't there
/// yet counts where it would be made.
fn leads_to(place: &Path) -> Result<Vec<PathBuf>, Refusal> {
    // A circle of links, a file where a folder above would be, or the null
    // device, which switches a login file off: nothing is there.
    let nothing = paths::is_loop(place)
        || paths::is_null_device(place)
        || place
            .symlink_metadata()
            .is_err_and(|e| e.kind() == ErrorKind::NotADirectory);
    if nothing {
        return Ok(Vec::new());
    }
    match paths::resolve(place) {
        Ok(found) => Ok(vec![found.real]),
        Err(Lost::Dangling) => paths::follow(place),
        Err(lost) => Err(lost.refusal(place)),
    }
}

/// Refuses because a login folder can't be looked through. The engine learns
/// its usual name only: what is wrong names files, so the owner alone reads it.
fn stops_every_change(usual: &str, why: Refusal) -> Refusal {
    Refusal::with_detail(
        format!(
            "Rook can't check {usual}, which a login reads, so it refuses every change to every \
             file until the owner has mended that."
        ),
        format!("What is wrong: {why}"),
    )
}

/// The repository that `target` lies in, if one does without holding the home
/// folder: a dotfiles folder is usually one.
fn repository_of(places: &Places, target: &Path) -> Option<PathBuf> {
    let repository = target
        .ancestors()
        .find(|folder| folder.join(".git").exists() && !places.holds_home(folder));
    repository.map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::super::testing::Scratch;
    use super::*;

    #[test]
    fn a_closed_folder_that_cant_be_followed_stops_every_change() {
        let s = Scratch::new("login-closed-folder");
        let shut = s.home().join("shut");
        s.dir(&shut);
        let vars = [("XDG_STATE_HOME", shut.join("state").into())];
        let places = Places::from(s.var(&vars)).unwrap();
        fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
        let judged = LoginFiles::now(&places);
        fs::set_permissions(&shut, fs::Permissions::from_mode(0o755)).unwrap();
        let why = judged.err().unwrap();
        // The folder's usual name, not a login folder in it, and no detail.
        assert_eq!(
            why.to_string(),
            "Rook can't check ~/.local/state, which a login reads, so it refuses every change to \
             every file until the owner has mended that."
        );
        assert!(why.for_owner().contains("denied"), "{}", why.for_owner());
    }

    // Invented paths, so that no test looks inside the system's own folders.
    #[test]
    fn the_systems_folders_hold_login_files_and_look_alikes_dont() {
        let s = Scratch::new("login-system");
        let places = Places::from(s.var(&[])).unwrap();
        let login = LoginFiles::now(&places).unwrap();
        let holds = |file: &str| login.holds(&s.project(), Path::new(file)).unwrap();
        for file in [
            "/boot/x",
            "/efi/x",
            "/etc/pam.d/x",
            "/etc/sddm.conf.d/x",
            "/usr/lib/modules/x",
            "/usr/share/sddm/x",
            "/ETC/x",
            "/etc",
        ] {
            assert!(holds(file), "{file}");
        }
        for file in ["/bootstrap/x", "/etcetera/x", "/srv/etc/x", "/opt/usr/x"] {
            assert!(!holds(file), "{file}");
        }
    }

    // A hard link stands in for a bind mount, which a test can't make: another
    // name, the same identity.
    #[test]
    fn a_login_file_is_known_by_its_identity_too() {
        let s = Scratch::new("login-identity");
        let places = Places::from(s.var(&[])).unwrap();
        let profile = s.home().join(".profile");
        let other = s.project().join("note.txt");
        s.file(&profile, "x");
        s.file(&s.project().join("plain.txt"), "x");
        s.hard_link(&profile, &other);
        let login = LoginFiles::now(&places).unwrap();
        let holds = |file: &Path| login.holds(&s.project(), file).unwrap();
        assert!(holds(&other));
        assert!(!holds(&s.project().join("plain.txt")));
    }
}
