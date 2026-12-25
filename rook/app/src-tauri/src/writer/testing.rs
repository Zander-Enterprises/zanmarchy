//! Lets a test act, or crash, at one moment of a write.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::Point;

/// What a test does when a write in its folder gets to a point.
type Waiting = (PathBuf, Point, Box<dyn FnOnce() + Send>);

static WAITING: Mutex<Vec<Waiting>> = Mutex::new(Vec::new());

/// Has `then` run when a write in the chat's `folder` gets to `point`.
pub(crate) fn at(folder: &Path, point: Point, then: impl FnOnce() + Send + 'static) {
    let entry = (folder.to_path_buf(), point, Box::new(then) as Box<_>);
    lock().push(entry);
}

/// The writer calls this at each point, and `replacer::add` after its move.
pub(crate) fn reached(folder: &Path, point: Point) {
    let mut waiting = lock();
    let due = |(wanted, at, _): &Waiting| wanted == folder && *at == point;
    let Some(index) = waiting.iter().position(due) else {
        return;
    };
    let (_, _, then) = waiting.remove(index);
    // Not under the lock: `then` may panic, as a crash.
    drop(waiting);
    then();
}

/// Chat folders whose next write gets no temporary name.
static NAMELESS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Has the next write in the chat's `folder` get no temporary name, as when the
/// system can't give random bytes.
pub(crate) fn without_a_name(folder: &Path) {
    let mut nameless = NAMELESS.lock().unwrap_or_else(PoisonError::into_inner);
    nameless.push(folder.to_path_buf());
}

/// `named`, or a failure if a test asked for one in `folder`.
pub(super) fn name_unless_asked(
    folder: &Path,
    named: io::Result<OsString>,
) -> io::Result<OsString> {
    let mut nameless = NAMELESS.lock().unwrap_or_else(PoisonError::into_inner);
    match nameless.iter().position(|wanted| wanted == folder) {
        Some(index) => {
            nameless.remove(index);
            Err(io::Error::other("no random bytes"))
        }
        None => named,
    }
}

/// Chat folders whose next replaced file has something that can't be kept.
static LOSING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Has the next replacement in the chat's `folder` find that the old file has
/// something a new one can't be given, as a group that is not the owner's.
pub(crate) fn that_loses_something(folder: &Path) {
    let mut losing = LOSING.lock().unwrap_or_else(PoisonError::into_inner);
    losing.push(folder.to_path_buf());
}

/// `lost`, or a loss if a test asked for one in `folder`.
pub(super) fn lost_unless_asked(folder: &Path, lost: Option<String>) -> Option<String> {
    let mut losing = LOSING.lock().unwrap_or_else(PoisonError::into_inner);
    match losing.iter().position(|wanted| wanted == folder) {
        Some(index) => {
            losing.remove(index);
            Some("Rook can't keep its group".to_string())
        }
        None => lost,
    }
}

fn lock() -> std::sync::MutexGuard<'static, Vec<Waiting>> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}
