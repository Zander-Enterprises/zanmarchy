//! Finds out which file a path from an engine really is. The path is hostile:
//! whatever can't be told for sure is an error, and the caller refuses it.

#[cfg(test)]
use std::cell::Cell;
use std::ffi::{CString, OsStr};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Mutex, PoisonError};
use std::thread;

use super::Refusal;
use crate::replacer::fd_path;

/// The most entries of each kind in `Budget` Rook walks through to judge one
/// tool call.
const WALK_LIMIT: usize = 200_000;

/// The most links in a row Rook follows to a missing file, as the kernel does.
const LINK_LIMIT: usize = 40;

/// The largest settings file Rook reads.
const SMALL: u64 = 1 << 20;

/// Characters that change how a path looks on a card without being seen:
/// direction marks, zero-width ones, joiners and the soft hyphen, the Hangul
/// fillers, the format marks of Mongolian, shorthand and music, and the tags and
/// variation selectors, which can carry a whole hidden text. One selector is left
/// out, U+FE0F: ordinary emoji are written with it.
const INVISIBLE: [(char, char); 15] = [
    ('\u{ad}', '\u{ad}'),
    ('\u{34f}', '\u{34f}'),
    ('\u{61c}', '\u{61c}'),
    ('\u{115f}', '\u{1160}'),
    ('\u{180b}', '\u{180f}'),
    ('\u{200b}', '\u{200f}'),
    ('\u{2028}', '\u{202e}'),
    ('\u{2060}', '\u{206f}'),
    ('\u{3164}', '\u{3164}'),
    ('\u{fe00}', '\u{fe0e}'),
    ('\u{feff}', '\u{feff}'),
    ('\u{ffa0}', '\u{ffa0}'),
    ('\u{1bca0}', '\u{1bca3}'),
    ('\u{1d173}', '\u{1d17a}'),
    ('\u{e0000}', '\u{e0fff}'),
];

/// A file's identity, the same under every name it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Id {
    dev: u64,
    ino: u64,
}

impl Id {
    pub fn of(meta: &Metadata) -> Id {
        Id {
            dev: meta.dev(),
            ino: meta.ino(),
        }
    }
}

/// An existing file or folder.
#[derive(Debug)]
pub struct Node {
    /// Kept open so that the kernel can't give its identity to another file
    /// while a card is open.
    _held: File,
    pub id: Id,
    pub is_dir: bool,
    pub links: u64,
}

/// Where a path leads once every link is followed.
#[derive(Debug)]
pub struct Found {
    pub real: PathBuf,
    /// None when nothing is there yet.
    pub node: Option<Node>,
}

/// Why a path could not be followed.
#[derive(Debug)]
pub enum Lost {
    /// A link to something that doesn't exist.
    Dangling,
    Unclear(String),
}

impl Lost {
    pub fn refusal(self, path: &Path) -> Refusal {
        let why = match self {
            Lost::Dangling => "it is a link to something that doesn't exist".to_string(),
            Lost::Unclear(why) => why,
        };
        Refusal::new(format!("Rook can't tell what {path:?} is: {why}"))
    }
}

/// Whether `c` can't be seen: a control character, or one of `INVISIBLE`.
pub fn is_unseen(c: char) -> bool {
    c.is_control() || INVISIBLE.iter().any(|(a, b)| (*a..=*b).contains(&c))
}

/// Refuses text that an engine and Rook might read as different paths, or
/// that a card can't show faithfully. A name that isn't UTF-8 reaches Rook
/// with U+FFFD in it, so that is refused too.
pub fn vet(text: &str) -> Result<&Path, Refusal> {
    let refuse = |why: &str| Err(Refusal::new(format!("the path {text:?} {why}")));
    let hidden = |c: char| c == char::REPLACEMENT_CHARACTER || is_unseen(c);
    if text.is_empty() {
        return refuse("is empty");
    }
    if text.chars().any(hidden) {
        return refuse("holds characters that can't be shown");
    }
    if text.trim() != text {
        return refuse("starts or ends with a space");
    }
    if text.starts_with('~') {
        return refuse("starts with ~, which not every program reads the same way");
    }
    if text.contains("://") || text.to_lowercase().starts_with("file:") {
        return refuse("is an address, not a path");
    }
    Ok(Path::new(text))
}

/// The path with `.` and `..` taken out by text alone, as many programs do
/// before they open it. The kernel follows links first, so the two can differ.
pub fn plain(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            part => out.push(part),
        }
    }
    out
}

/// Where following the absolute `path` leaves `folder`, a real path, or `None`
/// if it never does. It gives the path as it would go on from there. Only the
/// links that lie in the folder are read, and nothing outside is looked at, so
/// the answer says nothing about what is out there.
pub fn leaves(folder: &Path, path: &Path) -> Option<PathBuf> {
    let parts = |path: &Path| {
        let all = path.components().filter(|part| *part != Component::CurDir);
        all.map(|part| part.as_os_str().to_owned())
            .collect::<Vec<_>>()
    };
    // The next part to follow is the last one.
    let mut rest = parts(path);
    rest.reverse();
    let mut at = PathBuf::new();
    let mut links = 0;
    while let Some(part) = rest.pop() {
        if part == ".." {
            at.pop();
            continue;
        }
        // The root, pushed, starts over.
        at.push(&part);
        // On the way to the folder, whose real path holds no link.
        if folder.starts_with(&at) {
            continue;
        }
        if !at.starts_with(folder) {
            at.extend(rest.into_iter().rev());
            return Some(plain(&at));
        }
        let Ok(target) = fs::read_link(&at) else {
            continue;
        };
        // A loop that stays inside: `resolve` refuses it.
        links += 1;
        if links > LINK_LIMIT {
            return None;
        }
        at.pop();
        rest.extend(parts(&target).into_iter().rev());
    }
    (!at.starts_with(folder)).then_some(at)
}

/// Follows an absolute path to the real one. The missing end of a path that
/// doesn't exist yet is kept as named.
pub fn resolve(path: &Path) -> Result<Found, Lost> {
    let unclear = |e: io::Error| Lost::Unclear(e.to_string());
    let mut missing = Vec::new();
    let mut at = path.to_path_buf();
    let held = loop {
        match open_path(&at) {
            Ok(held) => break held,
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(unclear(e)),
        }
        if at.symlink_metadata().is_ok() {
            return Err(Lost::Dangling);
        }
        let Some(name) = at.file_name() else {
            return Err(Lost::Unclear("it goes up from a missing folder".into()));
        };
        missing.push(name.to_owned());
        at.pop();
    };

    // The list closes /proc by name, but it can be mounted elsewhere too.
    if is_proc(&held).map_err(unclear)? {
        return Err(Lost::Unclear("it shows other programs' memory".into()));
    }
    let meta = held.metadata().map_err(unclear)?;
    if meta.nlink() == 0 {
        return Err(Lost::Unclear("it was just deleted".into()));
    }
    let mut real = fs::read_link(fd_path(&held)).map_err(unclear)?;
    if !real.is_absolute() {
        return Err(Lost::Unclear("it lies outside what Rook can see".into()));
    }
    if missing.is_empty() {
        if !meta.is_file() && !meta.is_dir() {
            return Err(Lost::Unclear("it is not a file or a folder".into()));
        }
        let node = Node {
            id: Id::of(&meta),
            is_dir: meta.is_dir(),
            links: meta.nlink(),
            _held: held,
        };
        return Ok(Found {
            real,
            node: Some(node),
        });
    }
    real.extend(missing.iter().rev());
    Ok(Found { real, node: None })
}

/// Which file a path leads to, if it leads to one.
pub fn identity(path: &Path) -> Option<Id> {
    fs::metadata(path).ok().map(|meta| Id::of(&meta))
}

/// Whether `path` leads to the null device, which some name or link to where
/// no file should be kept. By identity, not by name: a link to it is it too.
pub fn is_null_device(path: &Path) -> bool {
    identity(path).is_some_and(|found| identity(Path::new("/dev/null")) == Some(found))
}

/// The identities of a real path and of every folder above it, so a secret
/// folder is known even when it is mounted under another name.
pub fn ids_above(real: &Path) -> Result<Vec<Id>, Refusal> {
    let mut ids = Vec::new();
    for path in real.ancestors() {
        match path.symlink_metadata() {
            Ok(meta) => ids.push(Id::of(&meta)),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(unreadable(path, &e)),
        }
    }
    Ok(ids)
}

/// Whether `path` is `root` or lies below it, whatever the letter case.
pub fn is_under(path: &Path, root: &Path) -> bool {
    let mut parts = path.components();
    root.components().all(|wanted| {
        parts
            .next()
            .is_some_and(|part| fold(part.as_os_str()) == fold(wanted.as_os_str()))
    })
}

/// A name without letter case. Upper case first, so letters with several
/// lower-case forms come out alike.
pub fn fold(name: &OsStr) -> String {
    #[cfg(test)]
    FOLDS.set(FOLDS.get() + 1);
    name.to_string_lossy().to_uppercase().to_lowercase()
}

#[cfg(test)]
thread_local! {
    /// How often this thread folded a name, to test what a search costs.
    pub static FOLDS: Cell<usize> = const { Cell::new(0) };
}

/// Every name in a path, folded, without the leading slash.
pub fn folded_names(path: &Path) -> Vec<String> {
    path.components()
        .filter(|part| matches!(part, Component::Normal(_)))
        .map(|part| fold(part.as_os_str()))
        .collect()
}

/// How many more entries Rook walks through for one tool call, so that a call
/// that names many folders can't keep Rook busy.
pub struct Budget {
    /// In the folders the call names.
    pub searched: Entries,
    /// In the private folders, to know their files under other names. Apart,
    /// so that one hard link doesn't use up a large project's search.
    pub private: Entries,
}

/// What the owner can do about a limit that is passed in the folders a call
/// names. The first is for a look that judges one call. The others are for the
/// look before a session starts, and a Home chat has no smaller folder to start
/// in.
pub const CHOOSE_SMALLER: &str = "Choose a smaller folder";
pub const SMALLER_FOLDER: &str = "Start the session in a smaller folder";
pub const PROJECT_CHAT: &str = "Start a project chat instead";

impl Budget {
    /// The same, with another way out of a passed limit.
    pub fn advising(mut self, way_out: &'static str) -> Budget {
        self.searched.way_out = Some(way_out);
        self
    }

    /// What `advising` set, or else to choose a smaller folder.
    pub fn way_out(&self) -> &'static str {
        self.searched.way_out.unwrap_or(CHOOSE_SMALLER)
    }

    pub fn full() -> Budget {
        Budget::of(WALK_LIMIT, WALK_LIMIT)
    }

    pub fn of(searched: usize, private: usize) -> Budget {
        Budget {
            searched: Entries::new(searched, Some(CHOOSE_SMALLER)),
            private: Entries::new(private, None),
        }
    }
}

/// How many entries are left of a limit.
pub struct Entries {
    /// Atomic only so that the threads of a walk can share what holds it.
    left: AtomicUsize,
    limit: usize,
    /// What the owner can do about passing it. The look through the private
    /// places has nothing to offer, since no folder they choose makes those
    /// smaller, and it names no folder, which would show what is there.
    way_out: Option<&'static str>,
}

impl Entries {
    pub fn new(limit: usize, way_out: Option<&'static str>) -> Entries {
        Entries {
            left: AtomicUsize::new(limit),
            limit,
            way_out,
        }
    }

    fn spend(&self, folder: &Path) -> Result<(), Refusal> {
        let one_less = |left: usize| left.checked_sub(1);
        let spent = self
            .left
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, one_less);
        spent.map(drop).map_err(|_| self.passed(folder))
    }

    /// The refusal of a walk that reached its limit in `folder`.
    fn passed(&self, folder: &Path) -> Refusal {
        let limit = self.limit;
        Refusal::new(match self.way_out {
            Some(way_out) => format!(
                "there are more than {limit} files to check, and Rook stopped in {folder:?}. \
                 {way_out}"
            ),
            None => format!(
                "Rook can't tell whether a file with more than one name (a hard link) is a \
                 private one: its private places hold more than {limit} files, too many to \
                 look through. If it holds no password, key, token or other sign-in, a copy \
                 with one name only needs no such look."
            ),
        })
    }
}

/// The links directly inside `folder`.
pub fn links_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut links = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_symlink() {
            links.push(path);
        }
    }
    Ok(links)
}

/// The real path of what `link` leads to. `link` itself is a real path but for
/// its last name. A missing target counts by name, since an engine could make
/// it. A link that can't be followed for another reason is an error.
pub fn follow(link: &Path) -> Result<Vec<PathBuf>, Refusal> {
    match fs::canonicalize(link) {
        Ok(target) => Ok(vec![target]),
        Err(e) if e.kind() == ErrorKind::NotFound => follow_dead(link),
        Err(e) => Err(unreadable(link, &e)),
    }
}

/// Every name on the way from a dead link to the missing file, which may lie
/// behind more dead links.
fn follow_dead(link: &Path) -> Result<Vec<PathBuf>, Refusal> {
    let odd = |e: io::Error| unreadable(link, &e);
    let mut names = Vec::new();
    let mut at = link.to_path_buf();
    for _ in 0..LINK_LIMIT {
        // The last thing on the path that exists is the dead link.
        let dead = at
            .ancestors()
            .find(|path| path.symlink_metadata().is_ok())
            .unwrap_or(at.as_path());
        let mut target = dead.with_file_name(fs::read_link(dead).map_err(odd)?);
        target.extend(at.iter().skip(dead.iter().count()));
        let mut found = resolve(&target);
        if matches!(found, Err(Lost::Unclear(_))) {
            // It may go up from a missing folder, which an engine could make.
            target = climb(&target)?;
            found = resolve(&target);
        }
        names.push(plain(&target));
        match found {
            Ok(found) => {
                names.push(found.real);
                return Ok(names);
            }
            Err(Lost::Dangling) => at = target,
            Err(lost) => return Err(lost.refusal(link)),
        }
    }
    Err(Refusal::new(format!(
        "{link:?} leads through too many links"
    )))
}

/// Takes `.` and `..` out of a path with missing folders in it, as the kernel
/// would once they exist: each link is followed before a `..` goes up from it.
fn climb(path: &Path) -> Result<PathBuf, Refusal> {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if out.is_symlink() => {
                return Err(Refusal::new(format!(
                    "Rook can't tell what {path:?} is: it goes up from a dead link"
                )));
            }
            Component::ParentDir => {
                out.pop();
            }
            part => {
                out.push(part);
                match fs::canonicalize(&out) {
                    Ok(real) => out = real,
                    Err(e) if e.kind() == ErrorKind::NotFound => {}
                    Err(e) => return Err(unreadable(&out, &e)),
                }
            }
        }
    }
    Ok(out)
}

/// Whether `link` leads in a circle, so that no program can open it.
pub fn is_loop(link: &Path) -> bool {
    fs::metadata(link).is_err_and(|e| e.raw_os_error() == Some(libc::ELOOP))
}

/// Finds what a link leads to.
type Follow = dyn Fn(&Path) -> Result<Vec<PathBuf>, Refusal>;

/// `path` as named and as it really is, and if it is a folder, what the links
/// directly inside it lead to, as `follow` finds it. A `path` that can't be
/// followed is an error.
pub fn with_links(path: &Path, follow: &Follow) -> Result<Vec<PathBuf>, Refusal> {
    let path = plain(path);
    let found = resolve(&path).map_err(|lost| lost.refusal(&path))?;
    let mut all = vec![path];
    if found.node.is_some_and(|node| node.is_dir) {
        let links = links_in(&found.real).map_err(|e| unreadable(&found.real, &e))?;
        for link in links {
            all.extend(follow(&link)?);
        }
    }
    all.push(found.real);
    Ok(all)
}

/// Looks at one entry, and names the folder to enter for it, if any.
type Visit<'a> = dyn FnMut(&Path, &Metadata) -> Result<Option<PathBuf>, Refusal> + 'a;

/// Shows `visit` everything below `start` and enters the folders it returns.
pub fn walk(start: &Path, budget: &Entries, visit: &mut Visit<'_>) -> Result<(), Refusal> {
    let mut folders = vec![start.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in listing(&folder)? {
            budget.spend(&folder)?;
            let Some((path, meta)) = entry? else {
                continue;
            };
            folders.extend(visit(&path, &meta)?);
        }
    }
    Ok(())
}

/// The entries in `folder`, each with what it is, or None if it is gone by now.
/// A folder that is gone has none.
fn listing(
    folder: &Path,
) -> Result<impl Iterator<Item = Result<Option<(PathBuf, Metadata)>, Refusal>>, Refusal> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => Some(entries),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(unreadable(folder, &e)),
    };
    Ok(entries.into_iter().flatten().map(move |entry| {
        let path = entry.map_err(|e| unreadable(folder, &e))?.path();
        match path.symlink_metadata() {
            Ok(meta) => Ok(Some((path, meta))),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(unreadable(&path, &e)),
        }
    }))
}

/// The most threads of a `walk_judged`.
const WALKERS: usize = 8;

/// How many entries such a thread passes on at once.
const BATCH: usize = 256;

/// One entry of a listing, with what `judge` found.
type Judged<T> = Result<Option<(PathBuf, Metadata, T)>, Refusal>;

/// Some entries of one folder, and whether they are its last.
struct Batch<T> {
    folder: PathBuf,
    entries: Vec<Judged<T>>,
    last: bool,
}

/// The `Visit` of a `walk_judged`, which also gets what `judge` found.
pub type JudgedVisit<'a, T> =
    dyn FnMut(&Path, &Metadata, T) -> Result<Option<PathBuf>, Refusal> + 'a;

/// `walk` for a large tree: several threads list the folders and `judge` their
/// entries. `visit` still sees one entry at a time, a folder before what is in
/// it, and only what it returns is listed.
pub fn walk_judged<T: Send>(
    start: &Path,
    budget: &Entries,
    judge: &(dyn Fn(&Path, &Metadata) -> T + Sync),
    visit: &mut JudgedVisit<'_, T>,
) -> Result<(), Refusal> {
    let threads = thread::available_parallelism().map_or(1, |n| n.get().min(WALKERS));
    let (queue, queued) = mpsc::channel();
    let (done, batches) = mpsc::sync_channel(threads);
    let queued = Mutex::new(queued);
    thread::scope(|scope| {
        for _ in 0..threads {
            let (queued, done) = (&queued, done.clone());
            scope.spawn(move || list_queued(queued, &done, judge));
        }
        // Takes both ends, so that they close when it returns and the threads end.
        visit_batches(start, budget, visit, queue, batches)
    })
}

/// The main thread's half of `walk_judged`.
fn visit_batches<T>(
    start: &Path,
    budget: &Entries,
    visit: &mut JudgedVisit<'_, T>,
    queue: Sender<PathBuf>,
    batches: Receiver<Batch<T>>,
) -> Result<(), Refusal> {
    let ended = || Refusal::new("Rook's look through the folder broke off".into());
    queue.send(start.to_path_buf()).map_err(|_| ended())?;
    let mut waiting = 1;
    while waiting > 0 {
        let batch = batches.recv().map_err(|_| ended())?;
        for entry in batch.entries {
            budget.spend(&batch.folder)?;
            let Some((path, meta, judged)) = entry? else {
                continue;
            };
            if let Some(folder) = visit(&path, &meta, judged)? {
                queue.send(folder).map_err(|_| ended())?;
                waiting += 1;
            }
        }
        waiting -= usize::from(batch.last);
    }
    Ok(())
}

/// One thread of `walk_judged`: lists folders until nobody waits for more.
fn list_queued<T>(
    queued: &Mutex<Receiver<PathBuf>>,
    done: &SyncSender<Batch<T>>,
    judge: &(dyn Fn(&Path, &Metadata) -> T + Sync),
) {
    loop {
        let next = queued.lock().unwrap_or_else(PoisonError::into_inner).recv();
        let Ok(folder) = next else {
            return;
        };
        // A panic here would leave the other side waiting for this folder.
        let listed = catch_unwind(AssertUnwindSafe(|| list_judged(&folder, done, judge)));
        let why = match listed {
            Ok(Ok(true)) => continue,
            // What is still queued is nobody's to list.
            Ok(Ok(false)) => return,
            Ok(Err(why)) => why,
            Err(_) => Refusal::new(format!("Rook's look through {folder:?} failed")),
        };
        let entries = vec![Err(why)];
        let failed = Batch {
            folder,
            entries,
            last: true,
        };
        if done.send(failed).is_err() {
            return;
        }
    }
}

/// Lists and judges one folder, and passes the entries on in batches. Says
/// whether anybody still takes them.
fn list_judged<T>(
    folder: &Path,
    done: &SyncSender<Batch<T>>,
    judge: &(dyn Fn(&Path, &Metadata) -> T + Sync),
) -> Result<bool, Refusal> {
    let batch = |entries, last| Batch {
        folder: folder.to_path_buf(),
        entries,
        last,
    };
    let mut entries = Vec::new();
    for entry in listing(folder)? {
        entries.push(entry.map(|found| {
            found.map(|(path, meta)| {
                let judged = judge(&path, &meta);
                (path, meta, judged)
            })
        }));
        if entries.len() < BATCH {
            continue;
        }
        if done
            .send(batch(std::mem::take(&mut entries), false))
            .is_err()
        {
            return Ok(false);
        }
    }
    Ok(done.send(batch(entries, true)).is_ok())
}

/// The text of a settings file, or None if there is none. Never waits on a
/// pipe left in its place.
pub fn read_small(path: &Path) -> Result<Option<String>, Refusal> {
    let opened = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path);
    let file = match opened {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(unreadable(path, &e)),
    };
    let meta = file.metadata().map_err(|e| unreadable(path, &e))?;
    if !meta.is_file() || meta.len() > SMALL {
        return Err(Refusal::new(format!("{path:?} is not a small text file")));
    }
    let mut text = String::new();
    file.take(SMALL)
        .read_to_string(&mut text)
        .map_err(|e| unreadable(path, &e))?;
    Ok(Some(text))
}

pub fn unreadable(path: &Path, error: &io::Error) -> Refusal {
    Refusal::new(format!("Rook can't check {path:?}: {error}"))
}

/// Opens a path only to look at it. The kernel refuses the special links in
/// /proc (`self/root`, `<pid>/cwd`, `self/fd/N`): they would lead Rook
/// somewhere else than the engine.
fn open_path(path: &Path) -> io::Result<File> {
    open_how(path, libc::O_PATH, libc::RESOLVE_NO_MAGICLINKS)
}

/// What whoever asked can do about a file that changed meanwhile.
pub const ASK_AGAIN: &str = " Ask for it again";

/// Opens the file at the real path `real` to read it, if it is still the one in
/// `node`, or None if nothing was there and still nothing is. A real path holds
/// no link, so the kernel is told to follow none.
pub fn open_judged(real: &Path, node: Option<&Node>) -> Result<Option<File>, Refusal> {
    let changed = || {
        Refusal::new(format!(
            "{real:?} changed while Rook looked at it.{ASK_AGAIN}"
        ))
    };
    // A pipe put there meanwhile must not keep Rook waiting.
    let flags = libc::O_RDONLY | libc::O_NONBLOCK | libc::O_NOCTTY;
    let file = match open_how(real, flags, libc::RESOLVE_NO_SYMLINKS) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound && node.is_none() => return Ok(None),
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(changed()),
        Err(e) => return Err(unreadable(real, &e)),
    };
    let meta = file.metadata().map_err(|e| unreadable(real, &e))?;
    let is_judged = node.is_some_and(|node| node.id == Id::of(&meta));
    if !is_judged || !meta.is_file() {
        return Err(changed());
    }
    Ok(Some(file))
}

/// Opens the folder at the real path `real`, only to hold it, following no link.
pub fn open_real_folder(real: &Path) -> io::Result<File> {
    let flags = libc::O_PATH | libc::O_DIRECTORY;
    open_how(real, flags, libc::RESOLVE_NO_SYMLINKS)
}

fn open_how(path: &Path, flags: i32, resolve: u64) -> io::Result<File> {
    let name = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: open_how holds only integers, for which zero is valid.
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (flags | libc::O_CLOEXEC) as u64;
    how.resolve = resolve;
    // SAFETY: name and how outlive the call, and the size is how's own.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            libc::AT_FDCWD,
            name.as_ptr(),
            &raw const how,
            size_of::<libc::open_how>(),
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the kernel just gave Rook this descriptor, and nothing else owns it.
    Ok(unsafe { File::from_raw_fd(fd as i32) })
}

/// Whether a file belongs to a procfs, wherever that is mounted.
fn is_proc(file: &File) -> io::Result<bool> {
    // SAFETY: statfs holds only integers, for which zero is valid.
    let mut info: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: the descriptor is open, and info outlives the call.
    if unsafe { libc::fstatfs(file.as_raw_fd(), &raw mut info) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info.f_type == libc::PROC_SUPER_MAGIC)
}
