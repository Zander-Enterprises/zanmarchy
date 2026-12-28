//! The files that may hold a sign-in or personal data but stay open: no mode
//! reads one without a card. See docs/rook-engines.md.

use std::ffi::OsStr;
use std::path::Path;
use std::sync::LazyLock;

use super::git_side;
use super::paths;
use super::secrets::{ENGINE_SETTINGS, HOME_AND_COPIES, HOME_ONLY, Runs};

/// Names of files that can hold a sign-in or personal data, which a project may
/// have. A name with `*` is matched against the file's own name. Any other
/// counts wherever it lies in a path, so what is below a folder of that name
/// counts too. The names of `HOME_ONLY` and `ENGINE_SETTINGS` count as well.
const NAMES_THAT_ASK: &[&str] = &[
    // Folders and files named for what they keep.
    "secrets",
    ".secrets",
    "secrets.json",
    "secrets.yaml",
    "secrets.yml",
    "secrets.toml",
    // Package and build tools.
    ".yarnrc",
    "gradle.properties",
    "settings.xml",
    "settings-security.xml",
    "nuget.config",
    "auth.json",
    "pip.conf",
    "key.properties",
    "keystore.properties",
    // Cloud, web server and container tools.
    "credentials",
    "credentials.json",
    "credentials.csv",
    "*credentials.csv",
    "accesskeys.csv",
    "*accesskeys.csv",
    "token.json",
    "serviceaccount.json",
    "serviceaccountkey.json",
    "*service-account*.json",
    "*service_account*.json",
    "*-firebase-adminsdk-*.json",
    "client_secret*.json",
    "kubeconfig",
    "*.kubeconfig",
    "*kubeconfig*.yaml",
    "*kubeconfig*.yml",
    ".dockercfg",
    ".htpasswd",
    // A project's own variables and settings.
    ".env*",
    "*.env",
    ".dev.vars",
    "local.settings.json",
    "wp-config.php",
    // Magento keeps its database password there, though it is source code.
    "env.php",
    // Terraform's files.
    "*.tfvars",
    "*.tfvars.json",
    "*.tfstate",
    "*.tfplan",
    // Keys, also SSH keys kept outside `.ssh`.
    "id_rsa",
    "id_dsa",
    "id_ecdsa",
    "id_ed25519",
    "*.pem",
    "*.key",
    "*.p8",
    "*.p12",
    "*.pfx",
    "*.ppk",
    "*.asc",
    "*.ovpn",
    // Java's key stores.
    "*.jks",
    "*.keystore",
    // What was typed in a shell or a console, passwords too.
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
    // Database files and exports of them, which can hold personal data. `.sql`
    // files are mostly how a database is built, so they aren't here (#59).
    "*.db",
    "*.db3",
    "*.sqlite",
    "*.sqlite3",
    "*.sqlitedb",
    "*.duckdb",
    "*.duckdb.wal",
    "*.dbf",
    "*.mdb",
    "*.accdb",
    "*.mdf",
    "*.ibd",
    "*.myd",
    "*.rdb",
    "*.realm",
    "*.kdbx",
    "*.bacpac",
    "*.dump",
    "*.dmp",
];

/// Names of password lists, also as password managers name their exports. A
/// cloud chat never reads one, and a local chat asks first. They are not in
/// `NAMES_THAT_ASK`, which would change what a local chat may write.
const PASSWORD_LISTS: &[&str] = &[
    "*password.txt",
    "*password.csv",
    "password.json",
    "*passwords.txt",
    "*passwords.csv",
    "*passwords.json",
    // A browser's second download of one.
    "*passwords (*).csv",
    // Firefox, Bitwarden, LastPass, 1Password, Dashlane, NordPass, Proton Pass.
    "logins.csv",
    "bitwarden*export*.csv",
    "bitwarden*export*.json",
    "lastpass*.csv",
    "1password*.csv",
    "*.1pux",
    "*.1pif",
    "dashlane*.csv",
    "nordpass*.csv",
    "proton pass*.csv",
    "proton pass*.json",
];

/// What the name of a copy ends in.
const COPY_ENDINGS: &[&str] = &["~", ".bak", ".old", ".orig", ".save", ".backup"];

/// Of those, the ones that make a name with no ending of its own ask (#59).
const BACKUP_ENDINGS: &[&str] = &[".bak", ".backup"];

/// What SQLite adds to a database's name for the files beside it, which hold
/// parts of its data.
const SIDE_ENDINGS: &[&str] = &["-wal", "-shm", "-journal"];

/// The endings of source code: `env.ts` is a program, not a file of variables.
const SOURCE_ENDINGS: &[&str] = &[
    ".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".py", ".rb", ".go", ".rs",
    ".php", ".java", ".kt", ".swift", ".cs", ".c", ".h", ".cpp", ".hpp",
];

/// `listed` made ready to match, all folded: the names, with the usual ones,
/// apart from the patterns.
pub(super) fn matchers(listed: &[&str]) -> (Runs, Vec<String>) {
    let (patterns, names): (Vec<&str>, Vec<&str>) =
        listed.iter().partition(|name| name.contains('*'));
    // `HOME_AND_COPIES` are refused by their exact names; here their copies
    // are found too.
    let usual = HOME_ONLY
        .into_iter()
        .chain(HOME_AND_COPIES)
        .chain(ENGINE_SETTINGS);
    let folded = |pattern: &str| paths::fold(OsStr::new(pattern));
    (
        Runs::new(usual.chain(names)),
        patterns.into_iter().map(folded).collect(),
    )
}

/// Whether the file at `path` is one of those: by its name or that of the file
/// it belongs to, as a backup that doesn't say what it holds, or as the settings
/// of a Git folder.
pub fn needs_card_by_name(path: &Path) -> bool {
    static TABLE: LazyLock<(Runs, Vec<String>)> = LazyLock::new(|| matchers(NAMES_THAT_ASK));
    let (runs, patterns) = &*TABLE;
    let mut names = paths::folded_names(path);
    let Some(own) = names.pop() else {
        return false;
    };
    let file = original_of(&own);
    names.push(file.to_string());
    runs.in_names(&names)
        || patterns.iter().any(|pattern| fits(file, pattern))
        || is_env_file(file)
        || is_unnamed_backup(&own)
        || is_git_settings(path, &names, file)
}

/// Whether the file at `path`, or the one it is a copy of, is named as a list of
/// passwords.
pub fn is_password_list(path: &Path) -> bool {
    paths::folded_names(path).last().is_some_and(|own| {
        let file = original_of(own);
        PASSWORD_LISTS.iter().any(|pattern| fits(file, pattern))
    })
}

/// `name` less one mark of a copy or of a file beside another, and that mark.
fn one_copy_less(name: &str) -> Option<(&str, &str)> {
    // An editor keeps unsaved work as `#name#`.
    let unsaved = name
        .strip_prefix('#')
        .and_then(|rest| rest.strip_suffix('#'));
    if let Some(rest) = unsaved {
        return Some((rest, "#"));
    }
    let mut endings = COPY_ENDINGS.iter().chain(SIDE_ENDINGS);
    endings.find_map(|end| Some((name.strip_suffix(end)?, *end)))
}

/// The name of the file that `name` is a copy of or lies beside, or `name`
/// itself.
fn original_of(name: &str) -> &str {
    match one_copy_less(name) {
        Some((shorter, _)) if !shorter.is_empty() => original_of(shorter),
        _ => name,
    }
}

/// Whether `name` is a backup of something with no ending of its own, such as
/// `shop.bak`, also when it was copied again.
fn is_unnamed_backup(name: &str) -> bool {
    let Some((rest, mark)) = one_copy_less(name) else {
        return false;
    };
    // A dot at either end starts no ending: `.bashrc.bak`, `shop..bak`.
    let has_ending = original_of(rest).trim_matches('.').contains('.');
    (BACKUP_ENDINGS.contains(&mark) && !has_ending) || is_unnamed_backup(rest)
}

/// Whether `name` fits `pattern`, in which `*` stands for any run of characters.
pub(super) fn fits(name: &str, pattern: &str) -> bool {
    let Some((start, rest)) = pattern.split_once('*') else {
        return name == pattern;
    };
    name.strip_prefix(start).is_some_and(|left| {
        let mut cuts = left.char_indices().map(|(at, _)| at).chain([left.len()]);
        cuts.any(|at| fits(&left[at..], rest))
    })
}

/// Whether `name` is `env.` and more, as some name a file of variables.
fn is_env_file(name: &str) -> bool {
    name.starts_with("env.") && !SOURCE_ENDINGS.iter().any(|end| name.ends_with(end))
}

/// Whether `file` at `path` is a Git folder's settings, where a remote's address
/// can hold a token. Such a folder's name ends in `.git`, or else it is known
/// by what is in it.
fn is_git_settings(path: &Path, names: &[String], file: &str) -> bool {
    ["config", "config.worktree"].contains(&file)
        && (names.iter().any(|name| name.ends_with(".git"))
            || path.parent().is_some_and(git_side::is_git_dir))
}
