//! Reads what has changed in a repository, file by file, without changing it.
//! The rules it keeps are in docs/rook-git.md.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::read::{Name, Reader, Stamp, odd, text};
use super::run::{Args, GitError};

/// How many changed files are listed. `Status::total` counts them all.
pub const CHANGE_LIMIT: usize = 10_000;

/// Which changes of a file: last commit to index, or index to working folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Staged,
    Unstaged,
}

/// How a file differs on one side: staged (last commit to index) or unstaged
/// (index to working folder).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Added,
    Modified,
    Deleted,
    /// From `Change::from`.
    Renamed,
    /// Such as a file that became a link or a submodule.
    TypeChanged,
    /// Only ever unstaged.
    Untracked,
}

/// Which sides of a merge did what to a conflicted file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Conflict {
    BothModified,
    BothAdded,
    BothDeleted,
    AddedByUs,
    AddedByThem,
    DeletedByUs,
    DeletedByThem,
}

/// One changed file. With both `staged` and `unstaged` set, it was staged and
/// then changed again. Staged `Deleted` and unstaged `Untracked`: Git stops
/// tracking it, but it is still on the disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Change {
    pub path: Name,
    /// The old name, for the side that is `Renamed`.
    pub from: Option<Name>,
    pub staged: Option<Kind>,
    pub unstaged: Option<Kind>,
    /// A conflicted file is neither staged nor unstaged.
    pub conflict: Option<Conflict>,
    pub submodule: bool,
}

impl Change {
    pub fn kind(&self, area: Area) -> Option<Kind> {
        match area {
            Area::Staged => self.staged,
            Area::Unstaged => self.unstaged,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Upstream {
    pub name: Name,
    pub distance: Option<Distance>,
}

/// Commits only here, and only on the upstream, as of the last fetch. Unknown
/// when the upstream branch does not exist (any more).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Distance {
    pub ahead: u32,
    pub behind: u32,
}

/// Something Git is in the middle of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Merge,
    Rebase,
    ApplyPatches,
    CherryPick,
    Revert,
    Bisect,
}

/// As it reads in "A … is half finished here".
impl fmt::Display for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Operation::Merge => "merge",
            Operation::Rebase => "rebase",
            Operation::ApplyPatches => "series of patches",
            Operation::CherryPick => "cherry-pick",
            Operation::Revert => "revert",
            Operation::Bisect => "bisect",
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Status {
    /// None when the repository is not on any branch.
    pub branch: Option<Name>,
    /// None when there are no commits yet.
    pub commit: Option<String>,
    pub upstream: Option<Upstream>,
    pub operation: Option<Operation>,
    /// At most `CHANGE_LIMIT`.
    pub changes: Vec<Change>,
    /// How many there are; more than `changes` holds when the list is cut.
    pub total: usize,
}

/// Everything a refresh compares, so that a second edit to a file that was
/// changed already counts too.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Seen {
    answer: Vec<u8>,
    operation: Option<Operation>,
    files: Vec<Option<Stamp>>,
}

impl Reader<'_> {
    /// The branch, the operation in progress and every changed file.
    pub fn status(&self) -> Result<Status, GitError> {
        self.look().map(|(status, _)| status)
    }

    /// The same without untracked files, which can take long to find.
    pub(super) fn tracked_status(&self) -> Result<Status, GitError> {
        self.ask("--untracked-files=no").map(|(status, _)| status)
    }

    pub(super) fn look(&self) -> Result<(Status, Seen), GitError> {
        let (status, answer) = self.ask("--untracked-files=all")?;
        let files = status
            .changes
            .iter()
            .map(|c| self.path.join(&c.path).symlink_metadata().ok())
            .map(|meta| meta.as_ref().map(Stamp::of))
            .collect();
        let seen = Seen {
            answer,
            operation: status.operation,
            files,
        };
        Ok((status, seen))
    }

    /// The status, and Git's answer it was read from.
    fn ask(&self, untracked: &'static str) -> Result<(Status, Vec<u8>), GitError> {
        // Every option that a setting could change is given.
        let args = Args::new("status")
            .opt("--porcelain=v2")
            .opt("-z")
            .opt("--branch")
            .opt("--ahead-behind")
            .opt("--renames")
            .opt(untracked)
            .opt("--ignored=no");
        let answer = self.read(&args)?;
        let mut status = parse(&answer, CHANGE_LIMIT)?;
        status.operation = self.operation()?;
        Ok((status, answer))
    }

    /// The Git folder of this working folder: a linked one has its own.
    pub(super) fn git_folder(&self) -> Result<PathBuf, GitError> {
        let folder = self.read_line(&Args::new("rev-parse").opt("--absolute-git-dir"))?;
        Ok(PathBuf::from(OsString::from_vec(folder)))
    }

    /// Git keeps no single record of this: like `git status`, it looks for
    /// the files each operation leaves in the Git folder.
    fn operation(&self) -> Result<Option<Operation>, GitError> {
        let folder = self.git_folder()?;
        let has = |name: &str| folder.join(name).exists();
        if has("rebase-apply/applying") {
            return Ok(Some(Operation::ApplyPatches));
        }
        if has("rebase-merge") || has("rebase-apply") {
            return Ok(Some(Operation::Rebase));
        }
        if has("MERGE_HEAD") {
            return Ok(Some(Operation::Merge));
        }
        // Between two commits of a series only the list of what is left says
        // which operation it is.
        let todo = std::fs::read(folder.join("sequencer/todo")).unwrap_or_default();
        if self.has_ref(&folder, "CHERRY_PICK_HEAD")? || todo.starts_with(b"pick ") {
            return Ok(Some(Operation::CherryPick));
        }
        if self.has_ref(&folder, "REVERT_HEAD")? || todo.starts_with(b"revert ") {
            return Ok(Some(Operation::Revert));
        }
        Ok(has("BISECT_LOG").then_some(Operation::Bisect))
    }

    /// A ref such as `REVERT_HEAD` is a file, or an entry in a reftable.
    fn has_ref(&self, folder: &Path, name: &str) -> Result<bool, GitError> {
        if folder.join(name).exists() {
            return Ok(true);
        }
        if !folder.join("reftable").exists() {
            return Ok(false);
        }
        let args = Args::new("rev-parse")
            .opt("--verify")
            .opt("--quiet")
            .name(name);
        match self.read(&args) {
            Ok(_) => Ok(true),
            Err(GitError::Failed { code: Some(1), .. }) => Ok(false),
            Err(e) => Err(e),
        }
    }
}

fn parse(answer: &[u8], limit: usize) -> Result<Status, GitError> {
    let mut status = Status::default();
    // Where each file is in the list that Git was told to stop tracking.
    let mut deleted: HashMap<Name, usize> = HashMap::new();
    let mut parts = answer.split(|&b| b == 0);
    while let Some(part) = parts.next() {
        let change = match part.first() {
            None => continue,
            Some(b'#') => {
                header(part, &mut status)?;
                continue;
            }
            Some(b'?') => {
                let path = Name::new(part.get(2..).ok_or_else(|| odd("untracked"))?);
                // Git lists a file kept after `rm --cached` twice, the
                // untracked one after all tracked ones. It is one file.
                if let Some(&place) = deleted.get(&path) {
                    if let Some(change) = status.changes.get_mut(place) {
                        change.unstaged = Some(Kind::Untracked);
                    }
                    continue;
                }
                Change {
                    path,
                    from: None,
                    staged: None,
                    unstaged: Some(Kind::Untracked),
                    conflict: None,
                    submodule: false,
                }
            }
            Some(b'1') => tracked(part, 9, None)?,
            Some(b'2') => {
                let from = parts.next().ok_or_else(|| odd("rename"))?;
                tracked(part, 10, Some(Name::new(from)))?
            }
            Some(b'u') => conflicted(part)?,
            Some(_) => return Err(odd("status")),
        };
        if (change.staged, change.unstaged) == (Some(Kind::Deleted), None) {
            deleted.insert(change.path.clone(), status.total);
        }
        status.total += 1;
        if status.changes.len() < limit {
            status.changes.push(change);
        }
    }
    Ok(status)
}

fn header(part: &[u8], status: &mut Status) -> Result<(), GitError> {
    if let Some(id) = part.strip_prefix(b"# branch.oid ") {
        status.commit = (id != b"(initial)").then(|| text(id)).transpose()?;
    } else if let Some(name) = part.strip_prefix(b"# branch.head ") {
        status.branch = (name != b"(detached)").then(|| Name::new(name));
    } else if let Some(name) = part.strip_prefix(b"# branch.upstream ") {
        status.upstream = Some(Upstream {
            name: Name::new(name),
            distance: None,
        });
    } else if let Some(counts) = part.strip_prefix(b"# branch.ab ") {
        let counts = text(counts)?;
        let (ahead, behind) = counts.split_once(' ').ok_or_else(|| odd("branch.ab"))?;
        let number = |word: &str, sign: char| {
            word.strip_prefix(sign)
                .and_then(|n| n.parse().ok())
                .ok_or_else(|| odd("branch.ab"))
        };
        if let Some(upstream) = &mut status.upstream {
            upstream.distance = Some(Distance {
                ahead: number(ahead, '+')?,
                behind: number(behind, '-')?,
            });
        }
    }
    // Git may add headers; its manual asks to skip unknown ones.
    Ok(())
}

/// The first `count` fields. The last is the name, which may hold spaces.
fn fields(part: &[u8], count: usize) -> Result<Vec<&[u8]>, GitError> {
    let fields: Vec<&[u8]> = part.splitn(count, |&b| b == b' ').collect();
    if fields.len() != count || fields[1].len() != 2 {
        return Err(odd("status"));
    }
    Ok(fields)
}

fn tracked(part: &[u8], count: usize, from: Option<Name>) -> Result<Change, GitError> {
    let fields = fields(part, count)?;
    Ok(Change {
        path: Name::new(fields[count - 1]),
        from,
        staged: kind(fields[1][0])?,
        unstaged: kind(fields[1][1])?,
        conflict: None,
        submodule: fields[2].starts_with(b"S"),
    })
}

pub(super) fn kind(letter: u8) -> Result<Option<Kind>, GitError> {
    Ok(Some(match letter {
        b'.' => return Ok(None),
        b'A' => Kind::Added,
        b'M' => Kind::Modified,
        b'D' => Kind::Deleted,
        b'R' => Kind::Renamed,
        b'T' => Kind::TypeChanged,
        // `--renames` leaves copies out, so `C` never comes.
        _ => return Err(odd("status")),
    }))
}

fn conflicted(part: &[u8]) -> Result<Change, GitError> {
    let fields = fields(part, 11)?;
    let conflict = match fields[1] {
        b"UU" => Conflict::BothModified,
        b"AA" => Conflict::BothAdded,
        b"DD" => Conflict::BothDeleted,
        b"AU" => Conflict::AddedByUs,
        b"UA" => Conflict::AddedByThem,
        b"DU" => Conflict::DeletedByUs,
        b"UD" => Conflict::DeletedByThem,
        _ => return Err(odd("conflict")),
    };
    Ok(Change {
        path: Name::new(fields[10]),
        from: None,
        staged: None,
        unstaged: None,
        conflict: Some(conflict),
        submodule: fields[2].starts_with(b"S"),
    })
}

#[cfg(test)]
mod tests {
    use super::super::test_repo::{TestRepo, script};
    use super::*;
    use std::fs;

    #[test]
    fn each_kind_of_change_is_listed_on_its_side() {
        let r = TestRepo::new("kinds");
        for name in ["both", "gone", "gone-staged", "edited", "old-name", "link"] {
            r.write(name, format!("{name}\n1\n2\n3\n4\n5\n"));
        }
        r.commit_all();
        r.write("both", "staged\n");
        r.git(&["add", "both"]);
        r.write("both", "changed again\n");
        fs::remove_file(r.repo.join("gone")).unwrap();
        r.git(&["rm", "--quiet", "gone-staged"]);
        r.write("edited", "edited\n");
        r.git(&["mv", "old-name", "new-name"]);
        fs::remove_file(r.repo.join("link")).unwrap();
        std::os::unix::fs::symlink("both", r.repo.join("link")).unwrap();
        r.write("new-staged", "new\n");
        r.git(&["add", "new-staged"]);
        r.write("folder/untracked", "new\n");
        r.write("ignored", "secret\n");
        r.write(".git/info/exclude", "ignored\n");

        let status = r.status();
        let mut got: Vec<_> = status
            .changes
            .iter()
            .map(|c| (c.path.shown(), c.staged, c.unstaged))
            .collect();
        got.sort_by(|a, b| a.0.cmp(&b.0));
        let want = [
            ("both", Some(Kind::Modified), Some(Kind::Modified)),
            ("edited", None, Some(Kind::Modified)),
            ("folder/untracked", None, Some(Kind::Untracked)),
            ("gone", None, Some(Kind::Deleted)),
            ("gone-staged", Some(Kind::Deleted), None),
            ("link", None, Some(Kind::TypeChanged)),
            ("new-name", Some(Kind::Renamed), None),
            ("new-staged", Some(Kind::Added), None),
        ];
        assert_eq!(got, want.map(|(n, s, u)| (n.to_string(), s, u)));
        assert_eq!(status.total, want.len());
        assert_eq!(r.change("new-name").from, Some(Name::new(b"old-name")));
    }

    #[test]
    fn the_owners_settings_do_not_change_the_answer() {
        let r = TestRepo::new("settings");
        r.write("old", "1\n2\n3\n4\n5\n");
        r.write("source", "a\nb\nc\nd\ne\n");
        r.commit_all();
        r.git(&["mv", "old", "new"]);
        r.write("source", "a\nb\nc\nd\ne\nf\n");
        r.write("copy", "a\nb\nc\nd\ne\n");
        r.git(&["add", "."]);
        r.write("folder/one", "1");
        r.write("folder/two", "2");
        let before = r.status();
        assert_eq!(before.total, 5);
        for setting in ["copies", "false"] {
            r.config(&format!(
                "[status]\n\trenames = {setting}\n\tshowUntrackedFiles = no\n\
                 \trelativePaths = true\n\tbranch = false\n"
            ));
            assert_eq!(r.status(), before, "status.renames = {setting}");
        }
    }

    #[test]
    fn odd_file_names_come_through_whole() {
        let r = TestRepo::new("odd-names");
        let names: [&[u8]; 7] = [
            b" two  words ",
            b"line\nbreak",
            "fönster ☃".as_bytes(),
            b"not-utf8-\xff\xfe",
            b"-n",
            b"\"quoted\"\\",
            b"tab\there",
        ];
        for name in names {
            r.write(Name::new(name), "x\n");
        }
        let untracked = r.status();
        let mut got: Vec<_> = untracked.changes.iter().map(|c| c.path.bytes()).collect();
        let mut want = names.to_vec();
        got.sort_unstable();
        want.sort_unstable();
        assert_eq!(got, want);
        // Tracked and renamed files come in another form.
        r.git(&["add", "."]);
        r.commit_all();
        for name in names {
            let mut to = name.to_vec();
            to.extend_from_slice(b" \n2");
            fs::rename(r.repo.join(Name::new(name)), r.repo.join(Name::new(&to))).unwrap();
            r.git(&["add", "--all"]);
            let status = r.status();
            assert_eq!(status.changes.len(), 1);
            assert_eq!(status.changes[0].path.bytes(), to);
            assert_eq!(status.changes[0].from, Some(Name::new(name)));
            r.commit_all();
        }
    }

    #[test]
    fn a_file_kept_after_git_stops_tracking_it_is_one_entry() {
        let r = TestRepo::new("kept");
        r.write("f", "1\n");
        r.write("gone", "2\n");
        r.commit_all();
        r.git(&["rm", "--quiet", "--cached", "f"]);
        r.git(&["rm", "--quiet", "gone"]);
        let status = r.status();
        assert_eq!((status.changes.len(), status.total), (2, 2));
        let kept = r.change("f");
        assert_eq!(kept.kind(Area::Staged), Some(Kind::Deleted));
        assert_eq!(kept.kind(Area::Unstaged), Some(Kind::Untracked));
        assert_eq!(r.change("gone").unstaged, None);
        for area in [Area::Staged, Area::Unstaged] {
            assert!(r.reader().diff(&kept, area).unwrap().is_some(), "{area:?}");
        }
        // Counted once also when the list ends before it.
        let line = b"1 D. N... 100644 000000 000000 a b f\0? f\0";
        let cut = parse(line, 0).unwrap();
        assert_eq!((cut.changes.len(), cut.total), (0, 1));
    }

    #[test]
    fn the_branch_and_its_distance_from_upstream() {
        let r = TestRepo::new("branch");
        let status = r.status();
        assert_eq!(status.branch, Some(Name::new(b"main")));
        assert_eq!((status.commit, status.upstream), (None, None));
        r.write("f", "1");
        assert_eq!(r.status().total, 1);
        r.commit_all();
        r.git(&["branch", "topic"]);
        r.git(&["branch", "--set-upstream-to=topic"]);
        r.write("f", "2");
        r.commit_all();
        r.write("f", "3");
        r.commit_all();
        let distance = |ahead, behind| {
            Some(Upstream {
                name: Name::new(b"topic"),
                distance: Some(Distance { ahead, behind }),
            })
        };
        assert_eq!(r.status().upstream, distance(2, 0));
        r.git(&["reset", "--quiet", "--hard", "topic"]);
        r.git(&["checkout", "--quiet", "topic"]);
        r.write("g", "1");
        r.commit_all();
        r.git(&["checkout", "--quiet", "main"]);
        assert_eq!(r.status().upstream, distance(0, 1));
        // The upstream is gone.
        r.git(&["branch", "--quiet", "-D", "topic"]);
        assert_eq!(r.status().upstream.unwrap().distance, None);
        // On no branch.
        r.git(&["checkout", "--quiet", "--detach"]);
        let status = r.status();
        assert_eq!(status.branch, None);
        assert!(status.commit.is_some());
    }

    /// `main` and `topic` both changed `f`; `topic` also has a second commit.
    fn diverged(name: &str) -> TestRepo {
        let r = TestRepo::new(name);
        r.write("f", "base\n");
        r.commit_all();
        r.git(&["checkout", "--quiet", "-b", "topic"]);
        r.write("f", "theirs\n");
        r.commit_all();
        r.write("g", "more\n");
        r.commit_all();
        r.git(&["checkout", "--quiet", "main"]);
        r.write("f", "ours\n");
        r.commit_all();
        r
    }

    #[test]
    fn a_half_finished_operation_is_named() {
        let r = diverged("operations");
        assert_eq!(r.status().operation, None);
        let stops: [(&[&'static str], &[&'static str], Operation); 5] = [
            (&["merge", "topic"], &["merge", "--abort"], Operation::Merge),
            (
                &["cherry-pick", "topic~1", "topic"],
                &["cherry-pick", "--abort"],
                Operation::CherryPick,
            ),
            (
                &["revert", "--no-edit", "topic~1"],
                &["revert", "--abort"],
                Operation::Revert,
            ),
            (
                &["rebase", "topic"],
                &["rebase", "--abort"],
                Operation::Rebase,
            ),
            (
                &["bisect", "start"],
                &["bisect", "reset"],
                Operation::Bisect,
            ),
        ];
        for (start, end, operation) in stops {
            let _ = r.try_git(start);
            let status = r.status();
            assert_eq!(status.operation, Some(operation), "{start:?}");
            if operation != Operation::Bisect {
                assert_eq!(r.change("f").conflict, Some(Conflict::BothModified));
            }
            r.git(end);
            assert_eq!(r.status().operation, None, "{end:?}");
        }
        // A cherry-pick of two commits, after the first was settled by hand.
        let _ = r.try_git(&["cherry-pick", "topic~1", "topic"]);
        r.commit_all();
        assert_eq!(r.status().operation, Some(Operation::CherryPick));
    }

    #[test]
    fn a_linked_worktree_has_its_own_operation() {
        let r = diverged("worktree");
        r.git(&["worktree", "add", "--quiet", "--detach", "../linked"]);
        let linked = r.root.join("linked");
        let _ = r.try_git_in(&linked, &["merge", "topic"]);
        let there = Reader::new(&r.git, &linked).status().unwrap();
        assert_eq!(there.operation, Some(Operation::Merge));
        assert_eq!(r.status().operation, None);
    }

    #[test]
    fn conflicts_say_what_each_side_did() {
        let r = TestRepo::new("conflicts");
        r.write("ours-gone", "1\n");
        r.write("theirs-gone", "2\n");
        r.commit_all();
        r.git(&["checkout", "--quiet", "-b", "topic"]);
        r.git(&["rm", "--quiet", "theirs-gone"]);
        r.write("ours-gone", "changed\n");
        r.write("two new", "theirs\n");
        r.commit_all();
        r.git(&["checkout", "--quiet", "main"]);
        r.git(&["rm", "--quiet", "ours-gone"]);
        r.write("theirs-gone", "changed\n");
        r.write("two new", "ours\n");
        r.commit_all();
        let _ = r.try_git(&["merge", "topic"]);
        assert_eq!(r.change("ours-gone").conflict, Some(Conflict::DeletedByUs));
        assert_eq!(
            r.change("theirs-gone").conflict,
            Some(Conflict::DeletedByThem)
        );
        let both = r.change("two new");
        assert_eq!(both.conflict, Some(Conflict::BothAdded));
        assert_eq!((both.staged, both.unstaged), (None, None));
    }

    #[test]
    fn a_file_both_sides_renamed_is_three_conflicts() {
        let r = TestRepo::new("both-renamed");
        r.write("f", "1\n2\n3\n");
        r.commit_all();
        r.git(&["checkout", "--quiet", "-b", "topic"]);
        r.git(&["mv", "f", "theirs"]);
        r.commit_all();
        r.git(&["checkout", "--quiet", "main"]);
        r.git(&["mv", "f", "ours"]);
        r.commit_all();
        assert!(r.try_git(&["merge", "topic"]).is_err());
        assert_eq!(r.change("f").conflict, Some(Conflict::BothDeleted));
        assert_eq!(r.change("ours").conflict, Some(Conflict::AddedByUs));
        assert_eq!(r.change("theirs").conflict, Some(Conflict::AddedByThem));
    }

    #[test]
    fn a_long_list_is_cut_and_counted() {
        let answer = b"# branch.oid (initial)\0# branch.head main\0? a\0? b\0? c\0";
        let status = parse(answer, 2).unwrap();
        assert_eq!((status.changes.len(), status.total), (2, 3));
    }

    #[test]
    fn an_answer_in_another_form_is_an_error() {
        let bad: [&[u8]; 4] = [
            b"x what\0",
            b"1 .M N...\0",
            b"1 .Z N... 1 1 1 a b f\0",
            b"2 R. N... 1 1 1 a b R100 f",
        ];
        for answer in bad {
            assert!(parse(answer, 9).is_err(), "{answer:?}");
        }
    }

    #[test]
    fn reading_changes_nothing_and_runs_nothing() {
        let r = TestRepo::new("read-only");
        r.write("f", "one\n");
        r.write("g", "one\n");
        r.write("same", "one\n");
        r.write(".gitattributes", "f diff=evil\n");
        r.commit_all();
        r.write("g", "staged\n");
        r.git(&["add", "g"]);
        r.write("g", "two\n");
        // Same content, new time: Git would like to note that in the index.
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        fs::File::options()
            .write(true)
            .open(r.repo.join("same"))
            .unwrap()
            .set_modified(later)
            .unwrap();
        let ran = r.root.join("ran");
        let body = format!("echo \"$0 $*\" >> '{}'", ran.display());
        let evil = r.script("evil", &body);
        for hook in ["post-index-change", "reference-transaction"] {
            script(&r.repo.join(".git/hooks").join(hook), &body);
        }
        r.config(&format!("[core]\n\tfsmonitor = {}\n", evil.display()));
        // The owner's own config: allowed, but still not run on a read.
        r.global_config(&format!(
            "[diff]\n\texternal = {0}\n[diff \"evil\"]\n\tcommand = {0}\n\ttextconv = {0}\n",
            evil.display()
        ));
        r.write("f", "changed\n");
        let before = r.git_folder();
        let status = r.status();
        assert_eq!(status.total, 2);
        let mut diffs = 0;
        for change in &status.changes {
            for area in [Area::Staged, Area::Unstaged] {
                let diff = r.reader().diff(change, area).unwrap();
                diffs += usize::from(diff.is_some());
            }
        }
        // `f` unstaged, `g` on both sides.
        assert_eq!(diffs, 3);
        r.reader().in_the_way("HEAD").unwrap();
        // Compared by name: the whole folder would be a wall of bytes.
        let after = r.git_folder();
        let changed: Vec<_> = before
            .iter()
            .filter(|(file, old)| after.get(*file) != Some(*old))
            .map(|(file, _)| file)
            .collect();
        assert!(changed.is_empty(), "{changed:?}");
        assert_eq!(after.len(), before.len());
        assert!(!ran.exists(), "{}", fs::read_to_string(&ran).unwrap());
        // A plain `git status` does write the index and run the hook, so the
        // test shows something.
        r.git(&["status"]);
        assert_ne!(r.git_folder(), before);
        assert!(ran.exists());
        fs::remove_file(&ran).unwrap();
        // A plain `git diff` runs the external diff and, without that, the
        // textconv. Hooks write to `ran` too, but under another name.
        for words in [
            &["diff", "--", "f"][..],
            &["diff", "--no-ext-diff", "--", "f"],
        ] {
            r.git(words);
            let log = fs::read_to_string(&ran).unwrap_or_default();
            assert!(log.contains(evil.to_str().unwrap()), "{words:?}: {log}");
            fs::remove_file(&ran).unwrap();
        }
        // Programs in the repository's own config: not read at all.
        r.config(&format!("[diff]\n\texternal = {}\n", evil.display()));
        let error = r.reader().status().unwrap_err();
        assert!(matches!(error, GitError::RepositoryRunsPrograms(_)));
        assert!(!ran.exists(), "{}", fs::read_to_string(&ran).unwrap());
    }
}
