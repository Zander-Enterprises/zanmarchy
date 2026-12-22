//! The repositories the Git screen lists, and each one's default branch.
//! See docs/rook-git.md.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::run::{Args, Git, Kind, Options};

/// How long the remote may take to name its default branch.
const ASK_LIMIT: Duration = Duration::from_secs(20);

/// The repositories directly under `~/Documents/Projects`, by their real
/// paths, sorted. A link that leads outside that folder is skipped, and so is
/// anything that reaches `~/dotfiles`: the desktop is linked to it, and
/// switching a branch there could break login.
pub fn list(home: &Path) -> io::Result<Vec<PathBuf>> {
    let real = |path: PathBuf| path.canonicalize().unwrap_or(path);
    let projects = real(home.join("Documents/Projects"));
    let dotfiles = real(home.join("dotfiles"));
    let entries = match fs::read_dir(&projects) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut found = BTreeSet::new();
    for entry in entries {
        // A link that leads nowhere has no real path.
        let Ok(path) = entry?.path().canonicalize() else {
            continue;
        };
        let inside = path != projects && path.starts_with(&projects);
        let Some(git_dir) = git_dir(&path).filter(|_| inside) else {
            continue;
        };
        let touches_dotfiles = path.starts_with(&dotfiles)
            || dotfiles.starts_with(&path)
            || git_dir.starts_with(&dotfiles);
        if !touches_dotfiles {
            found.insert(path);
        }
    }
    Ok(found.into_iter().collect())
}

/// The real Git directory of a working tree: `.git` itself, or the folder a
/// `.git` file (a linked worktree) names.
fn git_dir(repo: &Path) -> Option<PathBuf> {
    let dot_git = repo.join(".git");
    let kind = fs::metadata(&dot_git).ok()?;
    if kind.is_dir() {
        return dot_git.canonicalize().ok();
    }
    if !kind.is_file() {
        return None;
    }
    let text = fs::read_to_string(&dot_git).ok()?;
    let named = text.strip_prefix("gitdir:")?.trim();
    repo.join(named).canonicalize().ok()
}

/// The default branch of `remote`: what the remote says now, or else what it
/// said at the last clone or fetch. None when neither is known.
pub fn default_branch(git: &Git, repo: &Path, remote: &str) -> Option<String> {
    let ask = Args::new("ls-remote")
        .opt("--symref")
        .name(remote)
        .opt("HEAD");
    let options = Options {
        time_limit: ASK_LIMIT,
        ..Options::default()
    };
    if let Ok(out) = git.run(repo, Kind::Read, &ask, options) {
        let text = String::from_utf8_lossy(&out.stdout);
        let branch = text.lines().find_map(|line| {
            let (target, name) = line.strip_prefix("ref: ")?.split_once('\t')?;
            (name == "HEAD").then(|| target.strip_prefix("refs/heads/"))?
        });
        if branch.is_some() {
            return branch.map(String::from);
        }
    }
    let kept = Args::new("for-each-ref")
        .opt_value("--format", "%(symref)")
        .name(format!("refs/remotes/{remote}/HEAD"));
    let out = git.read(repo, &kept).ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()?
        .strip_prefix(&format!("refs/remotes/{remote}/"))
        .map(String::from)
}

/// Whether `branch` is the default branch. While that is not known, `main`
/// and `master` both count.
pub fn is_protected(branch: &str, default: Option<&str>) -> bool {
    match default {
        Some(default) => branch == default,
        None => matches!(branch, "main" | "master"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_repo::TestRepo;
    use super::*;
    use std::os::unix::fs::symlink;

    fn repo_at(path: &Path) {
        fs::create_dir_all(path.join(".git")).unwrap();
    }

    #[test]
    fn only_repositories_inside_the_projects_folder_are_listed() {
        let s = TestRepo::new("repos-list");
        let home = s.root.join("home");
        let projects = home.join("Documents/Projects");
        assert_eq!(list(&home).unwrap(), Vec::<PathBuf>::new());
        repo_at(&projects.join("b"));
        repo_at(&projects.join("a"));
        fs::create_dir_all(projects.join("not-a-repository")).unwrap();
        fs::write(projects.join("a-file"), "x").unwrap();
        repo_at(&home.join("elsewhere"));
        symlink(home.join("elsewhere"), projects.join("link-out")).unwrap();
        symlink(projects.join("a"), projects.join("link-in")).unwrap();
        symlink(&projects, projects.join("link-to-itself")).unwrap();
        symlink("nowhere", projects.join("link-broken")).unwrap();
        let projects = projects.canonicalize().unwrap();
        assert_eq!(
            list(&home).unwrap(),
            [projects.join("a"), projects.join("b")]
        );
    }

    #[test]
    fn dotfiles_are_never_listed_however_they_are_reached() {
        let s = TestRepo::new("repos-dotfiles");
        let home = s.root.join("home");
        let projects = home.join("Documents/Projects");
        let dotfiles = home.join("dotfiles");
        repo_at(&dotfiles);
        fs::create_dir_all(dotfiles.join(".git/worktrees/w")).unwrap();
        fs::create_dir_all(projects.join("worktree")).unwrap();
        symlink(&dotfiles, projects.join("dotfiles")).unwrap();
        fs::write(
            projects.join("worktree/.git"),
            format!("gitdir: {}\n", dotfiles.join(".git/worktrees/w").display()),
        )
        .unwrap();
        fs::create_dir_all(projects.join("shared")).unwrap();
        symlink(dotfiles.join(".git"), projects.join("shared/.git")).unwrap();
        assert_eq!(list(&home).unwrap(), Vec::<PathBuf>::new());

        // Also when `~/dotfiles` itself leads into the projects folder.
        let moved = TestRepo::new("repos-dotfiles-inside");
        let home = moved.root.join("home");
        let inside = home.join("Documents/Projects/settings");
        repo_at(&inside);
        assert_eq!(list(&home).unwrap().len(), 1);
        symlink(&inside, home.join("dotfiles")).unwrap();
        assert_eq!(list(&home).unwrap(), Vec::<PathBuf>::new());
    }

    /// A second repository beside the first, with one commit on `branch`.
    fn server(s: &TestRepo, branch: &str) -> PathBuf {
        let path = s.root.join("server");
        fs::create_dir_all(&path).unwrap();
        let init = Args::new("init").opt_value("--initial-branch", branch);
        s.git.change(&path, &init).unwrap();
        let commit = Args::new("commit")
            .opt("--allow-empty")
            .opt_value("--message", "x");
        s.git.change(&path, &commit).unwrap();
        path
    }

    #[test]
    fn a_default_branch_with_another_name_is_found() {
        let s = TestRepo::new("repos-default");
        let server = server(&s, "trunk");
        s.config(&format!(
            "[remote \"origin\"]\n\turl = {}\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n",
            server.display()
        ));
        assert_eq!(
            default_branch(&s.git, &s.repo, "origin").as_deref(),
            Some("trunk")
        );
        // The remote's answer beats an older one kept in the clone, and the
        // kept one is used once the remote is gone.
        let fetch = Args::new("fetch").name("origin");
        s.git.change(&s.repo, &fetch).unwrap();
        let kept = Args::new("symbolic-ref")
            .name("refs/remotes/origin/HEAD")
            .name("refs/remotes/origin/trunk");
        s.git.change(&s.repo, &kept).unwrap();
        let rename = Args::new("branch").opt("-m").name("stable");
        s.git.change(&server, &rename).unwrap();
        assert_eq!(
            default_branch(&s.git, &s.repo, "origin").as_deref(),
            Some("stable")
        );
        fs::rename(&server, s.root.join("gone")).unwrap();
        assert_eq!(
            default_branch(&s.git, &s.repo, "origin").as_deref(),
            Some("trunk")
        );
    }

    #[test]
    fn without_a_known_default_main_and_master_are_protected() {
        let s = TestRepo::new("repos-no-default");
        assert_eq!(default_branch(&s.git, &s.repo, "origin"), None);
        assert!(is_protected("main", None));
        assert!(is_protected("master", None));
        assert!(!is_protected("topic", None));
        assert!(is_protected("trunk", Some("trunk")));
        assert!(!is_protected("main", Some("trunk")));
    }
}
