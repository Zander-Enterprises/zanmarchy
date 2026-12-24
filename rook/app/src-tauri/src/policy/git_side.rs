//! Finds the Git side around a path: Git directories, hooks folders and Git
//! config files. Git runs programs named there, so an engine that could write
//! them could have its code run later without a card.
//!
//! Rook reads the settings files itself instead of asking `git`, which would
//! start a program and leave out an include whose condition doesn't match now.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use super::Refusal;
use super::paths::{self, Lost, fold, is_under};
use super::secrets::{Places, Runs};

/// Names that belong to Git wherever they are. `.husky` and `.githooks` are
/// the usual hooks folders inside a project; husky's scripts lie beside the
/// folder its `core.hooksPath` names. The last three are Mercurial's, whose
/// settings can start a program as well.
static GIT_NAMES: LazyLock<Runs> = LazyLock::new(|| {
    Runs::new([
        ".git",
        ".gitconfig",
        ".gitmodules",
        ".config/git",
        ".husky",
        ".githooks",
        ".hg",
        ".hgrc",
        ".config/hg",
    ])
});

/// The most settings files Rook reads for one tool call.
const CONFIG_LIMIT: usize = 64;

/// What Git's settings around a path name.
#[derive(Debug, Default)]
pub struct GitSide {
    /// Folders whose files Git runs or copies into new repositories, and the
    /// files that links in them lead to.
    hooks: Vec<PathBuf>,
    /// Every settings file, whether it exists or not.
    configs: Vec<PathBuf>,
    /// Files a credential helper keeps passwords in, each with a settings file
    /// that names it.
    pub credentials: HashMap<PathBuf, PathBuf>,
}

impl GitSide {
    /// Reads the user's settings and those of every repository that holds one
    /// of `paths`.
    pub fn around(places: &Places, paths: &[&Path]) -> Result<GitSide, Refusal> {
        let mut side = GitSide::default();
        let mut looked_at = HashSet::new();
        let mut repositories = Vec::new();
        let mut files = places.git_configs();
        for root in paths.iter().flat_map(|path| path.ancestors()) {
            if !looked_at.insert(root) {
                continue;
            }
            let dirs = git_dirs(root)?;
            if !dirs.is_empty() {
                repositories.push(root);
            }
            for dir in dirs {
                files.push(dir.join("config"));
                files.push(dir.join("config.worktree"));
                side.hooks.push(dir.join("hooks"));
            }
        }
        side.read_all(places, files, &repositories)?;
        side.hooks.extend(places.git_folders());
        side.follow_hooks()?;
        Ok(side)
    }

    /// Refuses a write to `path` if it is part of the Git side.
    pub fn refuse_write(&self, path: &Path) -> Result<(), Refusal> {
        if self.lists(path) || path.ancestors().any(is_git_dir) {
            return Err(Refusal::new(format!(
                "{path:?} belongs to Git or Mercurial (a repository's own folder, a hooks \
                 folder or a config file), which engines may not write"
            )));
        }
        Ok(())
    }

    /// Whether an entry met on a walk is part of the Git side. The folders
    /// above it were looked at on the way.
    pub fn holds(&self, path: &Path, is_dir: bool) -> bool {
        self.lists(path) || (is_dir && is_git_dir(path))
    }

    /// Every hooks folder and settings file found, whether it exists or not.
    pub fn found(&self) -> impl Iterator<Item = &PathBuf> {
        self.hooks.iter().chain(&self.configs)
    }

    /// Whether the path alone says that it belongs to Git.
    fn lists(&self, path: &Path) -> bool {
        // `HEAD` is what turns a folder into a Git directory, so without it an
        // engine can't build one file by file.
        GIT_NAMES.holds(path)
            || path.file_name().is_some_and(|name| fold(name) == "head")
            || self.hooks.iter().any(|dir| is_under(path, dir))
            || self.configs.iter().any(|file| is_under(path, file))
    }

    fn read_all(
        &mut self,
        places: &Places,
        mut files: Vec<PathBuf>,
        repositories: &[&Path],
    ) -> Result<(), Refusal> {
        let mut seen = HashSet::new();
        while let Some(file) = files.pop() {
            if !seen.insert(file.clone()) {
                continue;
            }
            if seen.len() > CONFIG_LIMIT {
                return Err(Refusal::new("Git's settings are in too many files".into()));
            }
            if let Some(text) = paths::read_small(&file)? {
                let found = read_config(&text)
                    .map_err(|why| Refusal::new(format!("Rook can't read {file:?}: {why}")))?;
                let folder = file.parent().unwrap_or(Path::new("/"));
                for value in found.includes {
                    files.push(folder.join(expand(places, &value)?));
                }
                for value in found.hooks {
                    let dir = expand(places, &value)?;
                    // A relative one counts from the top of the repository.
                    self.hooks
                        .extend(repositories.iter().map(|root| root.join(&dir)));
                    if dir.is_absolute() {
                        self.hooks.push(dir);
                    }
                }
                for value in found.credentials {
                    let kept = expand(places, &value)?;
                    if !kept.is_absolute() {
                        return Err(unclear_value(
                            "Rook can't tell which credential file Git's settings mean",
                            &value,
                        ));
                    }
                    // Naming the null device is how some have Git keep no password.
                    if !paths::is_null_device(&kept) {
                        self.credentials.insert(kept, file.clone());
                    }
                }
            }
            // The file a linked config leads to is refused as well, also when
            // it doesn't exist yet: an engine could make it.
            match paths::resolve(&file) {
                Ok(found) => self.configs.push(found.real),
                Err(Lost::Dangling) => self.configs.extend(paths::follow(&file)?),
                Err(lost) => return Err(lost.refusal(&file)),
            }
            self.configs.push(paths::plain(&file));
        }
        Ok(())
    }

    /// Adds the real path of each hooks folder, and what the links in it lead
    /// to: a hook is often a link to a script in the project.
    fn follow_hooks(&mut self) -> Result<(), Refusal> {
        for dir in self.hooks.clone() {
            self.hooks.extend(paths::with_links(&dir, &paths::follow)?);
        }
        Ok(())
    }
}

/// The Git directories of a repository whose top folder is `root`, or none:
/// its own, and for a worktree also the one it shares.
fn git_dirs(root: &Path) -> Result<Vec<PathBuf>, Refusal> {
    let entry = root.join(".git");
    let meta = match fs::metadata(&entry) {
        Ok(meta) => meta,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(Vec::new());
        }
        Err(e) => return Err(paths::unreadable(&entry, &e)),
    };
    if meta.is_dir() {
        return Ok(vec![entry]);
    }
    let odd = || {
        Refusal::new(format!(
            "Rook can't tell which Git directory {entry:?} means"
        ))
    };
    let text = paths::read_small(&entry)?.ok_or_else(odd)?;
    let dir = root.join(text.strip_prefix("gitdir:").ok_or_else(odd)?.trim());
    let mut dirs = vec![dir.clone()];
    if let Some(shared) = paths::read_small(&dir.join("commondir"))? {
        dirs.push(dir.join(shared.trim()));
    }
    Ok(dirs)
}

/// The Git directory that the worktree `top` shares with its repository, if
/// both agree on it. An engine could write a `.git` file that names any other
/// repository, so only the layout Git itself makes counts: the worktree's own
/// folder lies in the repository's `worktrees` and names `top` in return.
pub fn shared_by_worktree(top: &Path) -> Result<Option<PathBuf>, Refusal> {
    let dirs = git_dirs(top)?;
    let [own, shared] = dirs.as_slice() else {
        return Ok(None);
    };
    let (Ok(own), Ok(shared)) = (fs::canonicalize(own), fs::canonicalize(shared)) else {
        return Ok(None);
    };
    let entry = top.join(".git");
    let named = paths::read_small(&own.join("gitdir"))?;
    // Git may keep this path relative to the worktree's own folder.
    let agrees = named.is_some_and(|text| paths::plain(&own.join(text.trim())) == entry);
    let inside = own.parent() == Some(shared.join("worktrees").as_path());
    Ok((agrees && inside && is_git_dir(&shared)).then_some(shared))
}

/// Whether `dir` is a Git directory, whatever its name: a bare repository, or
/// a worktree's own folder.
pub(super) fn is_git_dir(dir: &Path) -> bool {
    let has = |name: &str| dir.join(name).symlink_metadata().is_ok();
    has("HEAD") && (has("objects") || has("commondir"))
}

/// The settings that matter here, as written.
#[derive(Debug, Default, PartialEq, Eq)]
struct Config {
    includes: Vec<String>,
    hooks: Vec<String>,
    credentials: Vec<String>,
}

/// Reads a Git config file. Conditions on includes are ignored, so each one
/// counts. Anything unusual in a setting that matters is an error.
fn read_config(text: &str) -> Result<Config, String> {
    let mut found = Config::default();
    let mut section = String::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let mut line = line.trim();
        while line.starts_with('[') {
            let end = section_end(line).ok_or("a section has no end")?;
            section = line[1..end].trim().to_lowercase();
            line = line[end + 1..].trim_start();
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let list = match key.trim().to_lowercase().as_str() {
            "hookspath" | "templatedir" => &mut found.hooks,
            "path" if section.starts_with("include") => &mut found.includes,
            "helper" if section.starts_with("credential") => {
                let value = read_value(value)?;
                found.credentials.extend(helper_file(&value)?);
                continue;
            }
            _ => continue,
        };
        let value = read_value(value)?;
        // An empty value takes back an earlier one, which still counts here.
        // `/dev/null` is the usual way to switch hooks off.
        if !value.is_empty() && value != "/dev/null" {
            list.push(value);
        }
    }
    Ok(found)
}

/// Where a section's closing bracket is; one inside quotes doesn't count.
fn section_end(line: &str) -> Option<usize> {
    let mut quoted = false;
    let mut escaped = false;
    for (at, c) in line.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => quoted = !quoted,
            ']' if !quoted => return Some(at),
            _ => {}
        }
    }
    None
}

/// A value without its quotes and comment.
fn read_value(text: &str) -> Result<String, String> {
    let mut value = String::new();
    let mut quoted = false;
    let mut chars = text.trim().chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '#' | ';' if !quoted => break,
            '\\' => match chars.next() {
                Some(c @ ('"' | '\\')) => value.push(c),
                _ => return Err("a value holds an escape or goes on in the next line".into()),
            },
            c => value.push(c),
        }
    }
    if quoted {
        return Err("a value's quote has no end".into());
    }
    Ok(value.trim().to_string())
}

/// The file in `store --file=<path>`, if a credential helper names one.
fn helper_file(helper: &str) -> Result<Option<String>, String> {
    let Some((_, rest)) = helper.split_once("--file") else {
        return Ok(None);
    };
    let file = rest.trim_start_matches([' ', '=']);
    let odd = |c: char| c.is_whitespace() || "'\"$`\\;&|()<>".contains(c);
    if file.is_empty() || file.contains(odd) {
        return Err("a credential helper's file is unclear".into());
    }
    Ok(Some(file.to_string()))
}

/// A path as Git reads it in a setting. `~name` and `%(prefix)` depend on
/// things Rook doesn't know.
fn expand(places: &Places, value: &str) -> Result<PathBuf, Refusal> {
    if let Some(rest) = value.strip_prefix("~/") {
        return Ok(places.home().join(rest));
    }
    if value.starts_with(['~', '%', ':']) {
        return Err(unclear_value(
            "Rook can't tell which path a value in Git's settings means",
            value,
        ));
    }
    Ok(PathBuf::from(value))
}

/// Refuses over a value of Git's settings. A settings file holds what its owner
/// wrote there, so the value is for the owner and never for the model.
fn unclear_value(why: &str, value: &str) -> Refusal {
    Refusal::with_detail(format!("{why}."), format!("The value is {value:?}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn a_config_gives_up_its_hooks_includes_and_credential_files() {
        let text = "\u{feff}[core]\n\tHooksPath = \"my hooks\" # why\n\
                    [core] hooksPath=ci\n\
                    [includeIf \"gitdir:~/a]b/\"]\n  path = ../shared.cfg ; x\n\
                    [difftool \"x\"]\n path = /usr/bin/x\n\
                    [init]\ntemplateDir = ~/template\n\
                    [credential \"https://example.com\"]\n helper = store --file=~/.tokens\n\
                    helper = cache\n";
        let found = read_config(text).unwrap();
        assert_eq!(found.hooks, list(&["my hooks", "ci", "~/template"]));
        assert_eq!(found.includes, list(&["../shared.cfg"]));
        assert_eq!(found.credentials, list(&["~/.tokens"]));
    }

    #[test]
    fn an_unclear_setting_is_an_error() {
        for text in [
            "[core]\nhooksPath = a\\\nb",
            "[core]\nhooksPath = \"a",
            "[core]\nhooksPath = a\\tb",
            "[core\nhooksPath = a",
            "[credential]\nhelper = store --file \"$HOME/x\"",
        ] {
            assert!(read_config(text).is_err(), "{text:?}");
        }
        assert!(read_config("[alias]\nx = \"!f() { a\\n }; f\"").is_ok());
    }
}
