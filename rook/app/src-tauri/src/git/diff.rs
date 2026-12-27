//! Reads one changed file line by line, without changing it. The rules it
//! keeps are in docs/rook-git.md.

use std::fs::File;
use std::io::{ErrorKind, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::patch::{Hunk, Line, LineKind, Patch, parse_patch, whole_file};
use super::read::{
    LINK, NO_FILE, Name, Reader, Record, SUBMODULE, Stamp, failed, hex, index_entries, odd,
    records, text,
};
use super::run::{Args, GitError};
use super::status::{Area, Change, Kind};

/// A file with more bytes than this on either side gets no line diff.
pub const FILE_LIMIT: u64 = 5 * 1024 * 1024;

/// How often a file is read before giving up, if it changes meanwhile.
const TRIES: usize = 3;

/// Stands for the exact content and mode of both sides of a diff. Equal ones
/// mean that neither has changed since. `.gitattributes` and filters are not in
/// it, and they can change the lines: see docs/rook-git.md.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Fingerprint(String);

impl Fingerprint {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Only `Content::Text` can be made into a patch. A file that Git has no other
/// side for comes as `Content::RawText`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileDiff {
    pub path: Name,
    /// The old name of a renamed file.
    pub from: Option<Name>,
    pub area: Area,
    /// Git's modes, such as `100644` and `100755` (may be run as a program).
    /// None when the file is not there on that side.
    pub old_mode: Option<String>,
    pub new_mode: Option<String>,
    pub content: Content,
    pub fingerprint: Fingerprint,
    /// What this is the diff of, for `stage::carry_over`.
    #[serde(skip)]
    pub(super) change: Change,
}

/// One file of a commit, for showing only. It is a type of its own, without a
/// fingerprint, so that nothing can stage from it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CommittedDiff {
    pub path: Name,
    /// The old name of a renamed file.
    pub from: Option<Name>,
    /// As in `FileDiff`.
    pub old_mode: Option<String>,
    pub new_mode: Option<String>,
    pub content: Content,
}

/// Bytes before and after. None when the file is not there on that side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Sizes {
    pub old: Option<u64>,
    pub new: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Content {
    /// No hunks when only the name or the mode changed, or the file is empty.
    /// `cut` when lines are missing at the end.
    Text {
        hunks: Vec<Hunk>,
        cut: bool,
    },
    /// The whole of an untracked file, or of a conflicted one that our side
    /// does not have. The lines are as on the disk, not as Git would store
    /// them (line endings, filters), so they come without hunks: never make a
    /// patch from them. `stage` lets Git add an untracked file to a private
    /// index first and works from the lines that gives.
    RawText {
        lines: Vec<Line>,
        cut: bool,
    },
    Binary(Sizes),
    Image(Sizes),
    /// Over `FILE_LIMIT`.
    TooLarge(Sizes),
    /// A repository inside this one, by its commits. Both are None when it is
    /// not recorded yet.
    Submodule {
        old: Option<String>,
        new: Option<String>,
    },
    /// Kept outside Git by Git LFS. The sizes are the real file's.
    Lfs(Sizes),
}

/// A file as it is in the working folder.
#[derive(Debug)]
enum OnDisk {
    Missing,
    Folder,
    /// A pipe, socket or device: never opened.
    Special,
    File {
        bytes: Vec<u8>,
        executable: bool,
    },
    /// Over `FILE_LIMIT`: known by its size and times, not read.
    Large {
        stamp: Stamp,
        size: u64,
        executable: bool,
    },
    Link(Vec<u8>),
}

/// What a diff is made from besides Git's record of the file.
enum Side {
    /// The commit or empty tree that the index is compared with.
    Staged { base: String },
    /// The working file, and the sides of a conflict (empty without one).
    Unstaged { disk: OnDisk, stages: Vec<u8> },
    /// Two commits or trees. The change counts as a staged one.
    Committed { from: String, to: String },
}

/// Both sides of a diff at one moment.
struct Snapshot {
    side: Side,
    /// None for a file that Git does not track, or that has no "ours" side in
    /// a conflict.
    record: Option<Record>,
    /// The commits of a submodule.
    commits: Option<(Option<String>, Option<String>)>,
}

impl Snapshot {
    fn fingerprint(&self, change: &Change) -> Fingerprint {
        let mut hash = Sha256::new();
        // Each part goes in with its length, so none can run into the next.
        let mut add = |part: &[u8]| {
            hash.update((part.len() as u64).to_be_bytes());
            hash.update(part);
        };
        add(change.path.bytes());
        if let Some(record) = &self.record {
            add(&[record.status]);
            if let Some(from) = &record.from {
                add(from.bytes());
            }
            for part in [
                &record.old_mode,
                &record.new_mode,
                &record.old_id,
                &record.new_id,
            ] {
                add(part.as_bytes());
            }
        }
        if let Some((old, new)) = &self.commits {
            add(old.as_deref().unwrap_or("").as_bytes());
            add(new.as_deref().unwrap_or("").as_bytes());
        }
        let disk = match &self.side {
            // Not the base: a new commit that leaves this file alone changes
            // nothing here, and one that does not changes the record. A
            // committed diff never changes, so nothing asks for its fingerprint.
            Side::Staged { .. } | Side::Committed { .. } => {
                add(b"staged");
                return Fingerprint(hex(&hash.finalize()));
            }
            Side::Unstaged { disk, stages } => {
                add(b"unstaged");
                add(stages);
                disk
            }
        };
        match disk {
            OnDisk::Missing => add(b"missing"),
            OnDisk::Folder => add(b"folder"),
            OnDisk::Special => add(b"special"),
            OnDisk::File { bytes, executable } => {
                add(if *executable { b"program" } else { b"file" });
                add(bytes);
            }
            OnDisk::Large { stamp, .. } => {
                add(b"large");
                add(&stamp.bytes());
            }
            OnDisk::Link(target) => {
                add(b"link");
                add(target);
            }
        }
        Fingerprint(hex(&hash.finalize()))
    }

    fn modes(&self) -> (Option<String>, Option<String>) {
        if let Some(record) = &self.record {
            let there = |mode: &String| (mode != NO_FILE).then(|| mode.clone());
            return (there(&record.old_mode), there(&record.new_mode));
        }
        let new = match &self.side {
            Side::Staged { .. } | Side::Committed { .. } => None,
            Side::Unstaged { disk, .. } => match disk {
                OnDisk::Missing | OnDisk::Special => None,
                OnDisk::Folder => Some(SUBMODULE),
                OnDisk::Link(_) => Some(LINK),
                OnDisk::File { executable, .. } | OnDisk::Large { executable, .. } => {
                    Some(if *executable { "100755" } else { "100644" })
                }
            },
        };
        (None, new.map(String::from))
    }
}

impl Reader<'_> {
    /// The lines that differ on one side of a changed file. None when that
    /// side has no such change (any more): the status is out of date then.
    pub fn diff(&self, change: &Change, area: Area) -> Result<Option<FileDiff>, GitError> {
        for _ in 0..TRIES {
            let Some(before) = self.snapshot(change, area)? else {
                return Ok(None);
            };
            let fingerprint = before.fingerprint(change);
            let content = self.content(change, &before)?;
            // Git read the file by itself. Only when it is the same before
            // and after does the fingerprint belong to these lines.
            if self.fingerprint(change, area)?.as_ref() != Some(&fingerprint) {
                continue;
            }
            let Some(content) = content else {
                return Ok(None);
            };
            let (old_mode, new_mode) = before.modes();
            return Ok(Some(FileDiff {
                path: change.path.clone(),
                from: before.record.and_then(|record| record.from),
                area,
                old_mode,
                new_mode,
                content,
                fingerprint,
                change: change.clone(),
            }));
        }
        Err(failed(format!(
            "{} kept changing while Rook read it",
            change.path.shown()
        )))
    }

    /// The fingerprint a diff would have now. An action compares it with the
    /// one of the diff the owner saw.
    pub fn fingerprint(
        &self,
        change: &Change,
        area: Area,
    ) -> Result<Option<Fingerprint>, GitError> {
        let now = self.snapshot(change, area)?;
        Ok(now.map(|now| now.fingerprint(change)))
    }

    /// The same, with Git's record of the change that it stands for. None for
    /// an untracked file, which has no record.
    pub(super) fn fingerprinted(
        &self,
        change: &Change,
        area: Area,
    ) -> Result<Option<(Fingerprint, Option<Record>)>, GitError> {
        let now = self.snapshot(change, area)?;
        Ok(now.map(|now| (now.fingerprint(change), now.record)))
    }

    fn snapshot(&self, change: &Change, area: Area) -> Result<Option<Snapshot>, GitError> {
        let kind = change.kind(area);
        let conflicted = change.conflict.is_some() && area == Area::Unstaged;
        if kind.is_none() && !conflicted {
            return Ok(None);
        }
        if kind == Some(Kind::Untracked) {
            let disk = self.on_disk(&change.path)?;
            if matches!(disk, OnDisk::Missing | OnDisk::Special) || self.is_tracked(&change.path)? {
                return Ok(None);
            }
            return Ok(Some(Snapshot {
                side: Side::Unstaged {
                    disk,
                    stages: Vec::new(),
                },
                record: None,
                commits: None,
            }));
        }
        let side = match area {
            Area::Staged => Side::Staged {
                base: self.head_or_empty()?,
            },
            Area::Unstaged => {
                let stages = self.stages(&change.path)?;
                // Resolved since, or in conflict only now.
                if conflicted == stages.is_empty() {
                    return Ok(None);
                }
                Side::Unstaged {
                    disk: self.on_disk(&change.path)?,
                    stages,
                }
            }
        };
        let raw = self.compare(change, &side, &["--raw", "--no-abbrev", "-z"])?;
        let record = only_record(&raw, change)?;
        if record.is_none() && !conflicted {
            return Ok(None);
        }
        Ok(Some(self.with_commits(change, side, record)?))
    }

    /// Adds a submodule's commits, which Git's record may not hold.
    fn with_commits(
        &self,
        change: &Change,
        side: Side,
        record: Option<Record>,
    ) -> Result<Snapshot, GitError> {
        let is_submodule = record
            .as_ref()
            .is_some_and(|r| r.old_mode == SUBMODULE || r.new_mode == SUBMODULE);
        let commits = if is_submodule {
            let patch = self.patch(change, &side)?;
            Some((
                submodule_commit(&patch, LineKind::Removed)?,
                submodule_commit(&patch, LineKind::Added)?,
            ))
        } else {
            None
        };
        Ok(Snapshot {
            side,
            record,
            commits,
        })
    }

    /// The lines that differ in one file between two commits or trees. `change`
    /// has its kind on the staged side. None when there is no such change.
    pub(super) fn diff_committed(
        &self,
        from: &str,
        to: &str,
        change: &Change,
    ) -> Result<Option<CommittedDiff>, GitError> {
        let side = Side::Committed {
            from: from.into(),
            to: to.into(),
        };
        let raw = self.compare(change, &side, &["--raw", "--no-abbrev", "-z"])?;
        let Some(record) = only_record(&raw, change)? else {
            return Ok(None);
        };
        let both = self.with_commits(change, side, Some(record))?;
        let Some(content) = self.content(change, &both)? else {
            return Ok(None);
        };
        let (old_mode, new_mode) = both.modes();
        Ok(Some(CommittedDiff {
            path: change.path.clone(),
            from: both.record.and_then(|record| record.from),
            old_mode,
            new_mode,
            content,
        }))
    }

    /// The sides of a conflict the index holds for exactly this file, each as
    /// `<mode> <id> <stage>`. Empty when it is not in conflict.
    fn stages(&self, path: &Name) -> Result<Vec<u8>, GitError> {
        let args = Args::new("ls-files").opt("--unmerged").opt("-z").path(path);
        Ok(index_entries(&self.read(&args)?, path)?.join(&b'\t'))
    }

    /// Compares one file. These two subcommands never refresh the index and
    /// ignore most settings; `diff` does neither.
    fn compare(
        &self,
        change: &Change,
        side: &Side,
        output: &[&'static str],
    ) -> Result<Vec<u8>, GitError> {
        let (subcommand, kind) = match side {
            Side::Staged { .. } => ("diff-index", change.kind(Area::Staged)),
            Side::Unstaged { .. } => ("diff-files", change.kind(Area::Unstaged)),
            Side::Committed { .. } => ("diff-tree", change.kind(Area::Staged)),
        };
        let mut args = Args::new(subcommand)
            .opt("--no-ext-diff")
            .opt("--no-textconv")
            .opt("--no-color")
            // Only this kind of change: where a folder took a file's place,
            // the file's name also matches everything in the folder.
            .opt(match kind {
                Some(Kind::Added) => "--diff-filter=A",
                Some(Kind::Modified) => "--diff-filter=M",
                Some(Kind::Deleted) => "--diff-filter=D",
                Some(Kind::Renamed) => "--diff-filter=R",
                Some(Kind::TypeChanged) => "--diff-filter=T",
                // A conflict, compared with our side. Without `U`, or Git
                // would print the raw file name into the patch.
                Some(Kind::Untracked) | None => "--diff-filter=AMDT",
            })
            .opt(match kind {
                Some(Kind::Renamed) => "--find-renames",
                _ => "--no-renames",
            });
        for option in output {
            args = args.opt(option);
        }
        args = match side {
            Side::Staged { base } => args.opt("--cached").name(base),
            Side::Unstaged { .. } if change.conflict.is_some() => args.opt("--ours"),
            Side::Unstaged { .. } => args,
            Side::Committed { from, to } => args.opt("-r").name(from).name(to),
        };
        if let (Some(Kind::Renamed), Some(from)) = (kind, &change.from) {
            args = args.path(from);
        }
        self.read(&args.path(&change.path))
    }

    fn patch(&self, change: &Change, side: &Side) -> Result<Patch, GitError> {
        let output = ["--patch", "--unified=3", "--inter-hunk-context=0"];
        parse_patch(&self.compare(change, side, &output)?)
    }

    /// What kind of content it is, and its lines if it has any to show. None
    /// when Git finds no difference after all.
    fn content(&self, change: &Change, now: &Snapshot) -> Result<Option<Content>, GitError> {
        if let Some((old, new)) = now.commits.clone() {
            return Ok(Some(Content::Submodule { old, new }));
        }
        let disk = match &now.side {
            Side::Staged { .. } | Side::Committed { .. } => None,
            Side::Unstaged { disk, .. } => Some(disk),
        };
        if now.record.is_none() && matches!(disk, Some(OnDisk::Folder)) {
            return Ok(Some(Content::Submodule {
                old: None,
                new: None,
            }));
        }
        if self.is_lfs(&change.path, now)? {
            return Ok(Some(Content::Lfs(self.sizes(now, true)?)));
        }
        let sizes = self.sizes(now, false)?;
        let image = is_image(&change.path);
        if sizes.old.max(sizes.new) > Some(FILE_LIMIT) {
            return Ok(Some(if image {
                Content::Image(sizes)
            } else {
                Content::TooLarge(sizes)
            }));
        }
        let lines = match (&now.record, disk) {
            (Some(record), _) => {
                let patch = self.patch(change, &now.side)?;
                // Only the file's times differ, or line endings that Git
                // evens out.
                let same = record.status == b'M' && record.old_mode == record.new_mode;
                let empty = patch.hunks.is_empty() && !patch.cut && !patch.binary;
                if same && empty && change.conflict.is_none() {
                    return Ok(None);
                }
                (!patch.binary).then_some(Content::Text {
                    hunks: patch.hunks,
                    cut: patch.cut,
                })
            }
            (None, Some(OnDisk::File { bytes, .. } | OnDisk::Link(bytes))) => {
                whole_file(bytes).map(|(lines, cut)| Content::RawText { lines, cut })
            }
            // A conflict in a file that is gone here too.
            (None, _) => Some(Content::RawText {
                lines: Vec::new(),
                cut: false,
            }),
        };
        Ok(Some(match lines {
            Some(lines) => lines,
            None if image => Content::Image(sizes),
            None => Content::Binary(sizes),
        }))
    }

    fn sizes(&self, now: &Snapshot, lfs: bool) -> Result<Sizes, GitError> {
        let in_git = |mode: &str, id: &str| {
            if mode == NO_FILE {
                return Ok(None);
            }
            self.blob_size(id, lfs).map(Some)
        };
        let old = match &now.record {
            Some(record) => in_git(&record.old_mode, &record.old_id)?,
            None => None,
        };
        let new = match &now.side {
            Side::Staged { .. } | Side::Committed { .. } => match &now.record {
                Some(record) => in_git(&record.new_mode, &record.new_id)?,
                None => None,
            },
            Side::Unstaged { disk, .. } => match disk {
                OnDisk::File { bytes, .. } | OnDisk::Link(bytes) => {
                    let pointed = lfs.then(|| pointer_size(bytes)).flatten();
                    Some(pointed.unwrap_or(bytes.len() as u64))
                }
                OnDisk::Large { size, .. } => Some(*size),
                OnDisk::Missing | OnDisk::Folder | OnDisk::Special => None,
            },
        };
        Ok(Sizes { old, new })
    }

    fn blob_size(&self, id: &str, lfs: bool) -> Result<u64, GitError> {
        let size = self.read_line(&Args::new("cat-file").opt("-s").name(id))?;
        let size: u64 = text(&size)?.parse().map_err(|_| odd("size"))?;
        // Git LFS keeps its pointers under 1024 bytes.
        if !lfs || size >= 1024 {
            return Ok(size);
        }
        let blob = self.read(&Args::new("cat-file").opt("blob").name(id))?;
        Ok(pointer_size(&blob).unwrap_or(size))
    }

    /// Whether `.gitattributes` gives the file to Git LFS.
    fn is_lfs(&self, path: &Name, now: &Snapshot) -> Result<bool, GitError> {
        let (old_mode, new_mode) = now.modes();
        if new_mode.or(old_mode).is_none_or(|mode| mode == LINK) {
            return Ok(false);
        }
        let args = Args::new("check-attr").opt("-z").opt("filter").path(path);
        // The name, `filter` and its value, each ended by a NUL.
        let answer = self.read(&args)?;
        let value = answer.split(|&b| b == 0).nth(2);
        Ok(value.is_some_and(|value| value == b"lfs"))
    }

    fn is_tracked(&self, path: &Name) -> Result<bool, GitError> {
        let path = path.without_slash();
        let answer = self.read(&Args::new("ls-files").opt("-z").path(&path))?;
        Ok(answer.split(|&b| b == 0).any(|name| name == path.bytes()))
    }

    fn on_disk(&self, path: &Name) -> Result<OnDisk, GitError> {
        let path = path.without_slash();
        let cannot = |e: std::io::Error| failed(format!("could not read {}: {e}", path.shown()));
        if self.is_behind_link(&path) {
            return Ok(OnDisk::Missing);
        }
        let full = self.path.join(&path);
        let meta = match full.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                return Ok(OnDisk::Missing);
            }
            Err(e) => return Err(cannot(e)),
        };
        if meta.is_symlink() {
            let target = full.read_link().map_err(cannot)?;
            return Ok(OnDisk::Link(target.as_os_str().as_bytes().to_vec()));
        }
        if meta.is_dir() {
            return Ok(OnDisk::Folder);
        }
        if !meta.is_file() {
            return Ok(OnDisk::Special);
        }
        // It may be swapped for a link or a pipe right now: follow no link,
        // wait for no writer, and look again at what was opened.
        let file = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&full)
            .map_err(cannot)?;
        let meta = file.metadata().map_err(cannot)?;
        if !meta.is_file() {
            return Ok(OnDisk::Special);
        }
        let executable = meta.permissions().mode() & 0o100 != 0;
        let mut bytes = Vec::new();
        if meta.len() <= FILE_LIMIT {
            let mut part = file.take(FILE_LIMIT + 1);
            part.read_to_end(&mut bytes).map_err(cannot)?;
        }
        if meta.len() > FILE_LIMIT || bytes.len() as u64 > FILE_LIMIT {
            return Ok(OnDisk::Large {
                stamp: Stamp::of(&meta),
                size: meta.len().max(bytes.len() as u64),
                executable,
            });
        }
        Ok(OnDisk::File { bytes, executable })
    }

    /// Git never follows a link inside the repository, so for it a file
    /// behind one is not there.
    fn is_behind_link(&self, path: &Name) -> bool {
        let relative: &std::path::Path = path.as_ref();
        relative
            .ancestors()
            .skip(1)
            .filter(|folder| !folder.as_os_str().is_empty())
            .any(|folder| self.path.join(folder).is_symlink())
    }
}

/// Git's record of this change. A name also stands for everything in a folder
/// of that name, and Git's patch would hold those files' hunks too: more than
/// one record is an error, never a guess.
fn only_record(raw: &[u8], change: &Change) -> Result<Option<Record>, GitError> {
    let mut found = records(raw)?;
    if found.len() > 1 {
        return Err(failed(format!(
            "Rook cannot tell the changes of {} from those of a folder with the same name",
            change.path.shown()
        )));
    }
    Ok(found.pop().filter(|record| {
        record.path == change.path && (record.from.is_none() || record.from == change.from)
    }))
}

fn submodule_commit(patch: &Patch, side: LineKind) -> Result<Option<String>, GitError> {
    patch
        .hunks
        .iter()
        .flat_map(|hunk| &hunk.lines)
        .filter(|line| line.kind == side)
        .find_map(|line| line.bytes.strip_prefix(b"Subproject commit "))
        .map(text)
        .transpose()
}

/// The size in a Git LFS pointer, the small text Git holds in place of the
/// file.
pub(super) fn pointer_size(blob: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(blob).ok()?;
    if !text.starts_with("version https://git-lfs.github.com/spec/") {
        return None;
    }
    text.lines()
        .find_map(|line| line.strip_prefix("size "))?
        .parse()
        .ok()
}

/// By its name; whether it is binary is Git's to say, so an SVG stays text.
fn is_image(path: &Name) -> bool {
    let path: &std::path::Path = path.as_ref();
    let extension = path.extension().unwrap_or_default().to_ascii_lowercase();
    [
        "png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "ico", "tif", "tiff", "heic", "jxl",
    ]
    .iter()
    .any(|known| extension == *known)
}

#[cfg(test)]
mod tests {
    use super::super::patch::{BYTE_LIMIT, LINE_LIMIT};
    use super::super::status::Conflict;
    use super::super::test_repo::TestRepo;
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    fn diff(r: &TestRepo, name: &str, area: Area) -> FileDiff {
        let change = r.change(name);
        let diff = r.reader().diff(&change, area).unwrap();
        diff.unwrap_or_else(|| panic!("no {area:?} diff of {name}"))
    }

    fn hunks(diff: &FileDiff) -> &[Hunk] {
        match &diff.content {
            Content::Text { hunks, cut: false } => hunks,
            other => panic!("not a whole text diff: {other:?}"),
        }
    }

    /// Each line as `<sign><old>:<new> <text>`, `$` marking a file's end
    /// without a line break.
    fn lines(diff: &FileDiff) -> Vec<String> {
        let number = |n: Option<u32>| n.map_or(String::new(), |n| n.to_string());
        let lines: Vec<&Line> = match &diff.content {
            Content::RawText { lines, cut: false } => lines.iter().collect(),
            _ => hunks(diff).iter().flat_map(|hunk| &hunk.lines).collect(),
        };
        lines
            .into_iter()
            .map(|line| {
                let sign = match line.kind {
                    LineKind::Context => ' ',
                    LineKind::Added => '+',
                    LineKind::Removed => '-',
                };
                let text = String::from_utf8_lossy(&line.bytes);
                let end = if line.no_newline { "$" } else { "" };
                format!(
                    "{sign}{}:{} {text}{end}",
                    number(line.old),
                    number(line.new)
                )
            })
            .collect()
    }

    #[test]
    fn a_file_staged_and_changed_again_has_two_diffs() {
        let r = TestRepo::new("two-diffs");
        r.write("f", "one\ntwo\nthree\n");
        r.commit_all();
        r.write("f", "one\n2\nthree\n");
        r.git(&["add", "f"]);
        r.write("f", "one\n2\nthree\nfour\n");
        assert_eq!(
            lines(&diff(&r, "f", Area::Staged)),
            [" 1:1 one", "-2: two", "+:2 2", " 3:3 three"]
        );
        assert_eq!(
            lines(&diff(&r, "f", Area::Unstaged)),
            [" 1:1 one", " 2:2 2", " 3:3 three", "+:4 four"]
        );
    }

    #[test]
    fn far_apart_changes_are_separate_hunks() {
        let r = TestRepo::new("hunks");
        let mut text: Vec<String> = (1..=30).map(|n| format!("line {n}")).collect();
        r.write("f", text.join("\n") + "\n");
        r.commit_all();
        text[2] = "@@ -1 +1 @@".into();
        text[24] = "diff --git a/x b/x".into();
        r.write("f", text.join("\n") + "\n");
        // The owner's settings must not move the hunks.
        r.global_config(
            "[diff]\n\tcontext = 9\n\tinterHunkContext = 99\n\tnoprefix = true\n\
             \tsuppressBlankEmpty = true\n\tmnemonicPrefix = true\n[color]\n\tui = always\n",
        );
        let diff = diff(&r, "f", Area::Unstaged);
        let ranges: Vec<_> = hunks(&diff)
            .iter()
            .map(|h| (h.old_start, h.old_lines, h.new_start, h.new_lines))
            .collect();
        assert_eq!(ranges, [(1, 6, 1, 6), (22, 7, 22, 7)]);
        let all = lines(&diff);
        assert!(all.contains(&"+:3 @@ -1 +1 @@".to_string()), "{all:?}");
        assert!(all.contains(&"+:25 diff --git a/x b/x".to_string()));
    }

    #[test]
    fn windows_endings_and_a_missing_last_line_break() {
        let r = TestRepo::new("endings");
        r.write("f", "one\r\n\r\ntwo\r\nend");
        r.commit_all();
        r.global_config("[diff]\n\tsuppressBlankEmpty = true\n");
        r.write("f", "one\r\n\r\n2\r\nend\n");
        let changed = diff(&r, "f", Area::Unstaged);
        assert_eq!(
            lines(&changed),
            [
                " 1:1 one\r",
                " 2:2 \r",
                "-3: two\r",
                "-4: end$",
                "+:3 2\r",
                "+:4 end"
            ]
        );
        let line = serde_json::to_value(&hunks(&changed)[0].lines[0]).unwrap();
        assert_eq!(line["text"], "one");
        assert_eq!(line["windows_ending"], true);
        // Empty lines, which the setting above prints without the space.
        r.write("f", "a\n\n\nb\n");
        r.commit_all();
        r.write("f", "a\n\n\nc");
        assert_eq!(
            lines(&diff(&r, "f", Area::Unstaged)),
            [" 1:1 a", " 2:2 ", " 3:3 ", "-4: b", "+:4 c$"]
        );
        r.write("new", "x\r\n\ny");
        assert_eq!(
            lines(&diff(&r, "new", Area::Unstaged)),
            ["+:1 x\r", "+:2 ", "+:3 y$"]
        );
    }

    #[test]
    fn raw_lines_are_marked_and_gone_once_git_knows_the_file() {
        let r = TestRepo::new("raw");
        r.write(".gitattributes", "* text=auto\n");
        r.commit_all();
        r.write("f", "one\r\ntwo\r\n");
        let untracked = diff(&r, "f", Area::Unstaged);
        assert!(matches!(untracked.content, Content::RawText { .. }));
        assert_eq!(lines(&untracked), ["+:1 one\r", "+:2 two\r"]);
        let shown = serde_json::to_value(&untracked).unwrap();
        assert_eq!(shown["content"]["kind"], "raw_text");
        // What Git would store has no `\r`: a patch of the lines above would
        // put other bytes into the index than `git add`.
        r.git(&["add", "--intent-to-add", "f"]);
        let known = diff(&r, "f", Area::Unstaged);
        assert_eq!(hunks(&known).len(), 1);
        assert_eq!(lines(&known), ["+:1 one", "+:2 two"]);
    }

    #[test]
    fn only_the_permissions_changed() {
        let r = TestRepo::new("mode");
        r.write("f", "x\n");
        r.commit_all();
        let file = r.repo.join("f");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        let unstaged = diff(&r, "f", Area::Unstaged);
        assert_eq!(unstaged.old_mode.as_deref(), Some("100644"));
        assert_eq!(unstaged.new_mode.as_deref(), Some("100755"));
        assert!(hunks(&unstaged).is_empty());
        r.git(&["add", "f"]);
        let staged = diff(&r, "f", Area::Staged);
        assert_eq!(staged.new_mode.as_deref(), Some("100755"));
        assert!(hunks(&staged).is_empty());
    }

    #[test]
    fn new_deleted_and_renamed_files() {
        for format in ["--object-format=sha1", "--object-format=sha256"] {
            let r = TestRepo::with_format("new", format);
            // Before the first commit.
            r.write("f", "1\n2\n3\n4\n5\n");
            assert_eq!(diff(&r, "f", Area::Unstaged).old_mode, None);
            r.git(&["add", "f"]);
            let first = diff(&r, "f", Area::Staged);
            assert_eq!(lines(&first), ["+:1 1", "+:2 2", "+:3 3", "+:4 4", "+:5 5"]);
            assert_eq!(first.old_mode, None);
            r.commit_all();
            r.git(&["mv", "f", "g"]);
            let same = diff(&r, "g", Area::Staged);
            assert!(hunks(&same).is_empty());
            assert_eq!(same.from, Some(Name::new(b"f")));
            r.write("g", "1\n2\n3\n4\n5\n6\n");
            r.git(&["add", "g"]);
            let renamed = diff(&r, "g", Area::Staged);
            assert_eq!(lines(&renamed).last().unwrap(), "+:6 6");
            assert_eq!(hunks(&renamed)[0].lines.len(), 4);
            r.commit_all();
            fs::remove_file(r.repo.join("g")).unwrap();
            let gone = diff(&r, "g", Area::Unstaged);
            assert_eq!(gone.new_mode, None);
            assert_eq!(lines(&gone).len(), 6);
        }
    }

    #[test]
    fn a_folder_in_a_files_place_is_kept_apart() {
        let r = TestRepo::new("folder");
        r.write("a", "file\n");
        r.commit_all();
        fs::remove_file(r.repo.join("a")).unwrap();
        r.write("a/b", "inside\n");
        r.git(&["add", "--all"]);
        assert_eq!(lines(&diff(&r, "a", Area::Staged)), ["-1: file"]);
        assert_eq!(lines(&diff(&r, "a/b", Area::Staged)), ["+:1 inside"]);
    }

    #[test]
    fn hunks_of_another_file_are_never_joined_in() {
        let r = TestRepo::new("joined");
        r.write("z", "1\n2\n3\n4\n5\n6\n");
        r.write("b/x", "a\nb\nc\nd\ne\nf\n");
        r.commit_all();
        // `z` becomes `b`, where a folder was, and `b/x` becomes `z/y`.
        fs::remove_file(r.repo.join("z")).unwrap();
        fs::rename(r.repo.join("b"), r.root.join("old")).unwrap();
        r.write("b", "1\n2\n3\n4\n5\n6\nedit\n");
        r.write("z/y", "a\nb\nc\nd\ne\nf\nother edit\n");
        r.git(&["add", "--all"]);
        let change = r.change("b");
        assert_eq!(change.from, Some(Name::new(b"z")));
        let error = r.reader().diff(&change, Area::Staged).unwrap_err();
        let GitError::Failed { message, .. } = &error else {
            panic!("not refused by Rook: {error:?}");
        };
        assert!(message.contains("cannot tell"), "{message}");
    }

    /// Runs `change_it` in the shell ahead of every patch Git makes of `f`.
    fn diff_while(r: &TestRepo, change_it: &str) -> Result<Option<FileDiff>, GitError> {
        r.write("f", "one\n");
        r.commit_all();
        r.write("f", "two\n");
        let change = r.change("f");
        let git = r.git_after(&format!(
            "case \" $* \" in *' --patch '*)\n{change_it}\n;;\nesac"
        ));
        Reader::new(&git, &r.repo).diff(&change, Area::Unstaged)
    }

    #[test]
    fn a_file_that_changes_while_it_is_read_is_read_again() {
        let r = TestRepo::new("retry");
        let once = r.root.join("once");
        let found = diff_while(
            &r,
            &format!(
                "[ -e '{once}' ] || {{ touch '{once}'; echo three >> '{file}'; }}",
                once = once.display(),
                file = r.repo.join("f").display()
            ),
        );
        let found = found.unwrap().unwrap();
        assert!(once.exists());
        assert_eq!(lines(&found), ["-1: one", "+:1 two", "+:2 three"]);
        assert_eq!(found.fingerprint, diff(&r, "f", Area::Unstaged).fingerprint);
    }

    #[test]
    fn a_file_that_keeps_changing_is_an_error() {
        let r = TestRepo::new("no-retry");
        let file = r.repo.join("f");
        let error = diff_while(&r, &format!("echo more >> '{}'", file.display())).unwrap_err();
        let GitError::Failed { message, .. } = &error else {
            panic!("another error: {error:?}");
        };
        assert!(message.contains("kept changing"), "{message}");
        let tries = fs::read_to_string(&file).unwrap().lines().count() - 1;
        assert_eq!(tries, TRIES);
    }

    #[test]
    fn a_link_is_shown_by_its_target_and_never_followed() {
        let r = TestRepo::new("link");
        fs::write(r.root.join("secret"), "secret\n").unwrap();
        r.write("f", "text\n");
        r.write("folder/f", "text\n");
        r.commit_all();
        fs::remove_file(r.repo.join("f")).unwrap();
        symlink("../secret", r.repo.join("f")).unwrap();
        symlink("../secret", r.repo.join("new")).unwrap();
        assert_eq!(
            lines(&diff(&r, "f", Area::Unstaged)),
            ["-1: text", "+:1 ../secret$"]
        );
        assert_eq!(lines(&diff(&r, "new", Area::Unstaged)), ["+:1 ../secret$"]);
        // The folder of a tracked file became a link to one outside.
        fs::rename(r.repo.join("folder"), r.root.join("outside")).unwrap();
        symlink("../outside", r.repo.join("folder")).unwrap();
        let gone = r.change("folder/f");
        let disk = r.reader().on_disk(&gone.path).unwrap();
        assert!(matches!(disk, OnDisk::Missing), "{disk:?}");
        assert_eq!(lines(&diff(&r, "folder/f", Area::Unstaged)), ["-1: text"]);
    }

    #[test]
    fn odd_names_have_diffs_too() {
        let r = TestRepo::new("odd-diffs");
        let names: [&[u8]; 4] = [b"two words", b"a\n@@ -1 +1 @@\n+x", b"not-\xff", b"*"];
        for name in names {
            r.write(Name::new(name), "old\n");
        }
        r.commit_all();
        for name in names {
            r.write(Name::new(name), "new\n");
        }
        let status = r.status();
        assert_eq!(status.changes.len(), names.len());
        for change in &status.changes {
            let diff = r.reader().diff(change, Area::Unstaged).unwrap().unwrap();
            assert_eq!(lines(&diff), ["-1: old", "+:1 new"], "{change:?}");
        }
    }

    /// `f` changed on both sides, and `gone` deleted on ours.
    fn with_conflicts(name: &str) -> TestRepo {
        let r = TestRepo::new(name);
        r.write("f", "base\n");
        r.write("gone", "base\n");
        r.commit_all();
        r.git(&["checkout", "--quiet", "-b", "topic"]);
        r.write("f", "theirs\n");
        r.write("gone", "theirs\n");
        r.commit_all();
        r.git(&["checkout", "--quiet", "main"]);
        r.write("f", "ours\n");
        r.git(&["rm", "--quiet", "gone"]);
        r.commit_all();
        assert!(r.try_git(&["merge", "topic"]).is_err());
        r
    }

    #[test]
    fn a_resolved_conflict_is_out_of_date() {
        let r = with_conflicts("resolved");
        // `gone` keeps its content: only the index tells that it is resolved.
        let conflicts = [
            ("f", Conflict::BothModified),
            ("gone", Conflict::DeletedByUs),
        ];
        for (name, conflict) in conflicts {
            let change = r.change(name);
            assert_eq!(change.conflict, Some(conflict));
            let print = r.reader().fingerprint(&change, Area::Unstaged).unwrap();
            assert!(print.is_some(), "{name}");
            r.git(&["add", name]);
            let print = r.reader().fingerprint(&change, Area::Unstaged).unwrap();
            assert_eq!(print, None, "{name}");
            assert_eq!(r.reader().diff(&change, Area::Unstaged).unwrap(), None);
        }
    }

    #[test]
    fn a_conflicts_fingerprint_holds_their_side_too() {
        let r = with_conflicts("their-side");
        r.write("f", "mine\n");
        let first = diff(&r, "f", Area::Unstaged).fingerprint;
        r.git(&["merge", "--abort"]);
        r.git(&["checkout", "--quiet", "topic"]);
        r.write("f", "their next one\n");
        r.commit_all();
        r.git(&["checkout", "--quiet", "main"]);
        assert!(r.try_git(&["merge", "topic"]).is_err());
        // The same file on the disk, and the same side of ours.
        r.write("f", "mine\n");
        assert_ne!(diff(&r, "f", Area::Unstaged).fingerprint, first);
    }

    #[test]
    fn a_conflicted_file_is_compared_with_our_side() {
        let r = with_conflicts("conflict");
        let both = lines(&diff(&r, "f", Area::Unstaged));
        assert!(both.contains(&" 1:2 ours".to_string()), "{both:?}");
        assert!(both.iter().any(|line| line.ends_with(" theirs")));
        // We deleted it, so there is no side of ours: all of it is new.
        let gone = diff(&r, "gone", Area::Unstaged);
        assert!(matches!(gone.content, Content::RawText { .. }));
        assert_eq!(lines(&gone), ["+:1 theirs"]);
        let change = r.change("f");
        assert_eq!(r.reader().diff(&change, Area::Staged).unwrap(), None);
    }

    #[test]
    fn binary_files_and_images_have_sizes_and_no_lines() {
        let r = TestRepo::new("binary");
        r.write("data", b"\0\x01\x02");
        r.write("picture.PNG", b"\x89PNG\0");
        r.write("drawing.svg", "<svg/>\n");
        let sizes = |old, new| Sizes { old, new };
        let content = |name, area| diff(&r, name, area).content;
        assert_eq!(
            content("data", Area::Unstaged),
            Content::Binary(sizes(None, Some(3)))
        );
        r.git(&["add", "--all"]);
        assert_eq!(
            content("picture.PNG", Area::Staged),
            Content::Image(sizes(None, Some(5)))
        );
        assert!(matches!(
            content("drawing.svg", Area::Staged),
            Content::Text { .. }
        ));
        r.commit_all();
        r.write("data", b"\0\x01\x02\x03");
        assert_eq!(
            content("data", Area::Unstaged),
            Content::Binary(sizes(Some(3), Some(4)))
        );
    }

    #[test]
    fn very_large_files_and_long_diffs_are_not_shown_whole() {
        let r = TestRepo::new("large");
        for name in ["large", "large.png"] {
            let large = File::create(r.repo.join(name)).unwrap();
            large.set_len(FILE_LIMIT + 1).unwrap();
        }
        r.write("long", "line\n".repeat(LINE_LIMIT + 1));
        r.write("one-line", "x".repeat(BYTE_LIMIT + 1));
        let content = |name, area| diff(&r, name, area).content;
        let sizes = Sizes {
            old: None,
            new: Some(FILE_LIMIT + 1),
        };
        let area = Area::Unstaged;
        assert_eq!(content("large", area), Content::TooLarge(sizes));
        assert_eq!(content("large.png", area), Content::Image(sizes));
        let Content::RawText { lines, cut: true } = content("long", area) else {
            panic!("the long file is not cut");
        };
        assert_eq!(lines.len(), LINE_LIMIT);
        let nothing = Content::RawText {
            lines: vec![],
            cut: true,
        };
        assert_eq!(content("one-line", area), nothing);

        r.git(&["add", "--all"]);
        let area = Area::Staged;
        assert_eq!(content("large", area), Content::TooLarge(sizes));
        assert_eq!(content("large.png", area), Content::Image(sizes));
        let Content::Text { hunks, cut: true } = content("long", area) else {
            panic!("the long diff is not cut");
        };
        assert_eq!(hunks[0].lines.len(), LINE_LIMIT);
        assert_eq!(hunks[0].new_lines as usize, LINE_LIMIT + 1);
        assert!(hunks[0].cut);
        let nothing = Content::Text {
            hunks: vec![],
            cut: true,
        };
        assert_eq!(content("one-line", area), nothing);
    }

    #[test]
    fn a_submodule_is_shown_by_its_commits() {
        let r = TestRepo::new("submodule-diff");
        let folder = r.nested("sub");
        let before = r.change("sub/");
        let new = r.reader().diff(&before, Area::Unstaged).unwrap().unwrap();
        assert_eq!(
            new.content,
            Content::Submodule {
                old: None,
                new: None
            }
        );
        r.git(&["add", "sub"]);
        // It is tracked now, so what was read before is out of date.
        assert_eq!(r.reader().diff(&before, Area::Unstaged).unwrap(), None);
        let Content::Submodule { old: None, new } = diff(&r, "sub", Area::Staged).content else {
            panic!("not a new submodule");
        };
        let first = new.unwrap();
        r.commit_all();
        // Changed files inside it are its own business; a new commit shows.
        fs::write(folder.join("inside"), "2\n").unwrap();
        assert_eq!(r.status().total, 0);
        r.try_git_in(&folder, &["commit", "--quiet", "--all", "--message=2"])
            .unwrap();
        let moved = diff(&r, "sub", Area::Unstaged);
        let Content::Submodule {
            old,
            new: Some(new),
        } = moved.content
        else {
            panic!("not a submodule");
        };
        assert_eq!(old, Some(first.clone()));
        assert_ne!(new, first);
        // The id Git gives for the new side is all zeros, so the fingerprint
        // has to hold the commit itself.
        r.try_git_in(
            &folder,
            &["commit", "--quiet", "--allow-empty", "--message=3"],
        )
        .unwrap();
        assert_ne!(
            diff(&r, "sub", Area::Unstaged).fingerprint,
            moved.fingerprint
        );
    }

    #[test]
    fn an_lfs_file_is_shown_as_one() {
        let r = TestRepo::new("lfs");
        let pointer = |size: u32| {
            format!(
                "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {size}\n",
                "0".repeat(64)
            )
        };
        r.write(".gitattributes", "*.big filter=lfs diff=lfs -text\n");
        // No LFS program is set up here, so Git stores the pointer as it is.
        r.write("f.big", pointer(1234));
        r.git(&["add", "--all"]);
        let sizes = |old, new| Content::Lfs(Sizes { old, new });
        assert_eq!(
            diff(&r, "f.big", Area::Staged).content,
            sizes(None, Some(1234))
        );
        r.commit_all();
        r.write("f.big", "the real file\n");
        assert_eq!(
            diff(&r, "f.big", Area::Unstaged).content,
            sizes(Some(1234), Some(14))
        );
    }

    #[test]
    fn the_fingerprint_changes_with_the_content_and_only_then() {
        let r = TestRepo::new("fingerprint");
        r.write("f", "one\n");
        r.write("other", "one\n");
        r.commit_all();
        r.write("f", "two\n");
        let change = r.change("f");
        let print = |area| r.reader().fingerprint(&change, area).unwrap();
        let first = print(Area::Unstaged).unwrap();
        assert_eq!(diff(&r, "f", Area::Unstaged).fingerprint, first);
        // Same bytes written again, and a change elsewhere.
        r.write("f", "two\n");
        r.write("other", "two\n");
        r.git(&["add", "other"]);
        r.git(&["commit", "--quiet", "--message=other"]);
        assert_eq!(print(Area::Unstaged), Some(first.clone()));
        // Same size, other bytes.
        r.write("f", "TWO\n");
        let second = print(Area::Unstaged).unwrap();
        assert_ne!(second, first);
        // Permissions count too.
        let file = r.repo.join("f");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        assert_ne!(print(Area::Unstaged), Some(second));
        // The index moved under the same working file.
        r.write("f", "two\n");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(print(Area::Unstaged), Some(first.clone()));
        r.write("f", "index\n");
        r.git(&["add", "f"]);
        r.write("f", "two\n");
        assert_ne!(print(Area::Unstaged), Some(first));
        // A staged diff does not depend on the working file.
        let change = r.change("f");
        let staged = |r: &TestRepo| {
            let now = r.reader().fingerprint(&change, Area::Staged).unwrap();
            now.unwrap()
        };
        let before = staged(&r);
        r.write("f", "anything\n");
        assert_eq!(staged(&r), before);
        // Back to the index: there is no such change any more.
        r.write("f", "index\n");
        r.git(&["add", "f"]);
        assert_eq!(r.reader().diff(&change, Area::Unstaged).unwrap(), None);
    }

    #[test]
    fn a_large_files_fingerprint_changes_too() {
        let r = TestRepo::new("large-print");
        let file = r.repo.join("large");
        File::create(&file)
            .unwrap()
            .set_len(FILE_LIMIT + 1)
            .unwrap();
        let first = diff(&r, "large", Area::Unstaged).fingerprint;
        assert_eq!(diff(&r, "large", Area::Unstaged).fingerprint, first);
        File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_len(FILE_LIMIT + 2)
            .unwrap();
        assert_ne!(diff(&r, "large", Area::Unstaged).fingerprint, first);
    }

    #[test]
    fn a_partial_clone_is_read_without_fetching() {
        let r = TestRepo::new("partial");
        r.write("f", "one\n");
        r.commit_all();
        r.config("[uploadpack]\n\tallowFilter = true\n");
        let clone = Args::new("clone")
            .opt("--quiet")
            .opt("--no-checkout")
            .opt("--filter=blob:none")
            .url(format!("file://{}", r.repo.display()))
            .path("partial");
        r.git.change(&r.root, &clone).unwrap();
        let partial = r.root.join("partial");
        // Nothing is checked out, so `f` counts as deleted; its content was
        // never fetched.
        let reader = Reader::new(&r.git, &partial);
        let status = reader.status().unwrap();
        assert_eq!(status.changes[0].staged, Some(Kind::Deleted));
        assert!(reader.diff(&status.changes[0], Area::Staged).is_err());
        // A change may fetch, and gets the content, so the test shows
        // something.
        r.git
            .change(&partial, &Args::new("checkout").opt("--quiet").name("main"))
            .unwrap();
        assert_eq!(fs::read(partial.join("f")).unwrap(), b"one\n");
    }
}
