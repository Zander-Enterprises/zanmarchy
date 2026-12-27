//! Opening and listing project files for the editor. The page names a session
//! and a relative path; the project folder always comes from the store. See
//! docs/rook-editor.md.

pub mod app;
pub mod compare;
pub mod look;
pub mod marks;
pub mod names;
pub mod save;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::chat::folders::check_folder;
use crate::git::run::Git;
use crate::policy::{EditorFolder, EditorTarget, EditorVerdict, Policy, Refusal, plain};
use crate::store::{Folder, Session, SessionId, Store, StoreError};

/// The most entries one listing returns.
pub const MAX_ENTRIES: usize = 5_000;

/// The largest text file one `editor_open` reads, in bytes.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// Reads one environment variable, as the policy and the store need.
pub type ReadVar = dyn Fn(&str) -> Option<OsString> + Send + Sync;

/// What the editor needs from the rest of Rook.
pub struct Desk {
    /// Called when the store is first needed, and again if it failed.
    pub open_store: Box<dyn Fn() -> Result<Store, StoreError> + Send + Sync>,
    /// Reads one variable of Rook's environment.
    pub var: Box<ReadVar>,
}

/// The editor's state in Tauri. Its commands may read a file, so they run off
/// the main thread.
pub struct Editor {
    desk: Desk,
    store: Mutex<Option<Store>>,
    /// Files with text that isn't saved, over all chats.
    unsaved: AtomicUsize,
    /// Kept once found, as finding it runs it. For the marks.
    git: OnceLock<Git>,
}

/// What one entry directly in a folder is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    File,
    Folder,
}

/// One entry of a folder, relative to the project.
#[derive(Debug, Serialize)]
pub struct Entry {
    pub name: String,
    /// The path from the project's folder.
    pub path: String,
    pub kind: EntryKind,
    /// The policy refuses it, so it can't be opened.
    #[serde(skip_serializing_if = "is_false")]
    pub refused: bool,
}

/// Whether a flag is false, so that serializing an entry can leave it out.
fn is_false(value: &bool) -> bool {
    !*value
}

/// Entries directly in one folder, folders first and then by name.
#[derive(Debug, Serialize)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// More than `MAX_ENTRIES` entries are there; the rest were left out.
    pub cut: bool,
}

/// What `editor_open` returns.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OpenAnswer {
    /// The text, byte for byte, and a stamp of the file it came from.
    Text { text: String, stamp: String },
    /// The file may hold a sign-in; ask the owner before opening it. A yes is
    /// for this `file` only.
    Ask { file: String },
}

impl Editor {
    pub fn new(desk: Desk) -> Editor {
        Editor {
            desk,
            store: Mutex::new(None),
            unsaved: AtomicUsize::new(0),
            git: OnceLock::new(),
        }
    }

    /// Notes how many files have unsaved text, over all chats.
    pub fn set_unsaved(&self, count: usize) {
        self.unsaved.store(count, Ordering::SeqCst);
    }

    /// Whether any file has unsaved text.
    pub fn has_unsaved(&self) -> bool {
        self.unsaved.load(Ordering::SeqCst) != 0
    }

    /// Entries directly in `folder`, a path relative to the session's project.
    /// An empty `folder` is the project's folder.
    pub fn list(&self, session: i64, folder: &str) -> Result<Listing, String> {
        let session = self.session(SessionId(session))?;
        let policy = Policy::new(&self.desk.var).map_err(owner)?;
        let project = self.project_folder(&policy, &session.folder)?;
        let listing = policy
            .editor_folder(&project, Path::new(folder))
            .map_err(owner)?;
        list_folder(&listing, folder)
    }

    /// The text of one file in the session's project, or `Ask` when it may
    /// hold a sign-in and `confirmed` isn't the `file` of that question.
    pub fn open(
        &self,
        session: i64,
        path: &str,
        confirmed: Option<&str>,
    ) -> Result<OpenAnswer, String> {
        let session = self.session(SessionId(session))?;
        let policy = Policy::new(&self.desk.var).map_err(owner)?;
        let project = self.project_folder(&policy, &session.folder)?;
        let relative = Path::new(path);
        let target: EditorTarget = match policy.judge_editor(&project, relative) {
            EditorVerdict::Refused(refusal) => return Err(refusal.for_owner()),
            EditorVerdict::AskFirst(target) if confirmed != Some(&target.identity()) => {
                return Ok(OpenAnswer::Ask {
                    file: target.identity(),
                });
            }
            EditorVerdict::Allowed(target) | EditorVerdict::AskFirst(target) => target,
        };
        if target.is_folder() == Some(true) {
            return Err(format!("{path:?} is a folder, not a file"));
        }
        let Some(file) = target.open().map_err(owner)? else {
            return Err(format!("{path:?} does not exist"));
        };
        let (text, stamp) = read_file(&file, path)?;
        Ok(OpenAnswer::Text { text, stamp })
    }

    /// Reads from the store, opening it the first time it is needed.
    fn read_store<T>(
        &self,
        read: impl FnOnce(&Store) -> Result<T, StoreError>,
    ) -> Result<T, String> {
        let mut slot = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.is_none() {
            let opened = (self.desk.open_store)().map_err(|error| error.to_string())?;
            *slot = Some(opened);
        }
        let store = slot.as_ref().expect("the store was just opened");
        read(store).map_err(|error| error.to_string())
    }

    /// One session from the store.
    fn session(&self, id: SessionId) -> Result<Session, String> {
        let session = self.read_store(|store| store.session(id))?;
        session.ok_or_else(|| format!("there is no conversation with number {}", id.0))
    }

    /// The real folder of a session's project. Home sessions and project folders
    /// that hold Home are refused, since the editor opens project folders only.
    /// So is one that a link has replaced, by the chat's own rule.
    fn project_folder(&self, policy: &Policy, folder: &Folder) -> Result<PathBuf, String> {
        let path = match folder {
            Folder::Home(_) => {
                return Err("the editor opens project folders only, not the home folder".into());
            }
            Folder::Project(path) => path,
        };
        if !path.is_dir() {
            return Err(format!(
                "{} is not a folder Rook can open, or not any more",
                path.display()
            ));
        }
        let real = policy.session_folder(path).map_err(owner)?;
        if policy.holds_home(&real) {
            return Err(
                "the editor opens project folders only, not the home folder or a folder that holds it"
                    .into(),
            );
        }
        let is_chosen = self.read_store(|store| store.is_project(path))?;
        check_folder(policy, path, &real, is_chosen).map_err(|error| error.message)?;
        Ok(real)
    }
}

fn owner(refusal: Refusal) -> String {
    refusal.for_owner()
}

fn list_folder(listing: &EditorFolder, folder: &str) -> Result<Listing, String> {
    let read = listing.read().map_err(|error| {
        format!(
            "the folder {} can't be read: {error}",
            if folder.is_empty() { "." } else { folder }
        )
    })?;
    let mut entries = Vec::new();
    let mut cut = false;
    for item in read {
        let item = item.map_err(|error| {
            format!(
                "the folder {} can't be read: {error}",
                if folder.is_empty() { "." } else { folder }
            )
        })?;
        let raw_name = item.file_name();
        if raw_name == ".git" {
            continue;
        }
        if entries.len() >= MAX_ENTRIES {
            cut = true;
            break;
        }
        let checked = listing.check(&raw_name);
        let name = raw_name.to_string_lossy().into_owned();
        let path = plain(&Path::new(folder).join(&name))
            .to_string_lossy()
            .into_owned();
        let kind = match checked.is_folder {
            true => EntryKind::Folder,
            false => EntryKind::File,
        };
        entries.push(Entry {
            name,
            path,
            kind,
            refused: checked.refused,
        });
    }
    entries.sort_by(|a, b| {
        let folder_order = |entry: &Entry| entry.kind != EntryKind::Folder;
        folder_order(a)
            .cmp(&folder_order(b))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(Listing { entries, cut })
}

fn read_file(file: &File, path: &str) -> Result<(String, String), String> {
    let before = file
        .metadata()
        .map_err(|error| format!("{path:?} can't be read: {error}"))?;
    if !before.is_file() {
        return Err(format!("{path:?} is not a plain file"));
    }
    if before.len() > MAX_BYTES {
        return Err(too_large(path));
    }
    let mut bytes = Vec::new();
    let mut limited = file.take(MAX_BYTES);
    limited
        .read_to_end(&mut bytes)
        .map_err(|error| format!("{path:?} can't be read: {error}"))?;
    // The metadata and the bytes must describe the same version.
    let after = file
        .metadata()
        .map_err(|error| format!("{path:?} can't be read: {error}"))?;
    let unchanged = after.dev() == before.dev()
        && after.ino() == before.ino()
        && after.len() == before.len()
        && after.ctime() == before.ctime()
        && after.ctime_nsec() == before.ctime_nsec();
    if !unchanged || bytes.len() as u64 != before.len() {
        return Err(format!(
            "{path:?} changed while Rook read it. Ask for it again"
        ));
    }
    if bytes.contains(&0) {
        return Err(format!(
            "{path:?} holds a NUL byte, so it is not a text file"
        ));
    }
    let hash: [u8; 32] = Sha256::digest(&bytes).into();
    let text = String::from_utf8(bytes).map_err(|_| format!("{path:?} is not UTF-8 text"))?;
    Ok((text, stamp(&before, &hash)))
}

fn too_large(path: &str) -> String {
    format!("{path:?} is larger than 2 MiB, which is the editor's limit")
}

/// The stamp of the exact version read: device, inode, size, change time in
/// nanoseconds, and the SHA-256 of its bytes, as one opaque string.
fn stamp(meta: &std::fs::Metadata, hash: &[u8; 32]) -> String {
    let change_ns = i128::from(meta.ctime()) * 1_000_000_000 + i128::from(meta.ctime_nsec());
    let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}:{}:{}:{}:{}",
        meta.dev(),
        meta.ino(),
        meta.len(),
        change_ns,
        hex
    )
}
