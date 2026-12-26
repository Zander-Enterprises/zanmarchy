//! The server's files in `~/.config/zanmarchy/hub/`, private to the owner, and
//! whether "Connect a server" is on. While it is off, nothing in that folder is
//! read. See docs/rook-hub.md.

use std::ffi::OsString;
use std::fs::{self, Metadata, OpenOptions};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::json;
use tauri::Url;

use super::address;
use super::error::{Fault, HubError, Item, from_store};
use crate::store::file::{self, DIR_NAME};

/// The private-values folder, below the home folder. Engines can't open it
/// (policy/secrets.rs).
const PRIVATE_FOLDER: &str = ".config/zanmarchy";
const FOLDER: &str = "hub";
const CONNECTION: &str = "connection.json";
pub(super) const APPS: &str = "apps.json";
/// There while a server is connected. It lies in Rook's data folder, so that
/// off is known without looking at the hub's.
const SWITCH: &str = "hub-connected";
/// The largest file Rook reads or writes here.
const MAX_BYTES: u64 = 64 * 1024;

/// The connected server. No `Debug`: both are private.
pub struct Connection {
    pub server: Url,
    /// For the server API alone: never for an app's address.
    pub token: Option<String>,
}

/// `connection.json`.
#[derive(Deserialize)]
struct Stored {
    address: String,
    #[serde(default)]
    token: Option<String>,
}

/// Where the hub's files are for one owner. Nothing is opened until asked.
#[derive(Clone)]
pub struct Files {
    parent: PathBuf,
    folder: PathBuf,
    switch: PathBuf,
}

impl Files {
    /// `var` reads one environment variable, so tests use a home of their own.
    pub fn find(var: impl Fn(&str) -> Option<OsString>) -> Result<Files, HubError> {
        let data = file::data_home(&var).map_err(|_| HubError::NoHome)?;
        let home = var("HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_absolute())
            .ok_or(HubError::NoHome)?;
        let parent = home.join(PRIVATE_FOLDER);
        Ok(Files {
            folder: parent.join(FOLDER),
            parent,
            switch: data.join(DIR_NAME).join(SWITCH),
        })
    }

    /// The file that says a server is connected.
    pub fn switch(&self) -> &Path {
        &self.switch
    }

    /// Whether that file is there, refusing one that is not the owner's alone.
    pub fn switched_on(&self) -> Result<bool, HubError> {
        is_there_and_private(&self.switch, Item::Switch, false)
    }

    /// Off unless that file is there and the owner's alone.
    pub fn is_connected(&self) -> bool {
        self.switched_on() == Ok(true)
    }

    /// Turns it on, then writes the server's address and token. In this order a
    /// connect that fails or is cut off never leaves a token while it is off.
    /// A failed one takes back only a switch that it made itself.
    pub fn connect(&self, address: &str, token: Option<String>) -> Result<(), HubError> {
        let address = address.trim();
        if address::server(address).is_none() {
            return Err(HubError::BadServerAddress);
        }
        let token = clean_token(token)?;
        let text = json!({ "address": address, "token": token }).to_string();
        // A switch that can't be trusted is there too.
        let was_there = self.switched_on() != Ok(false);
        file::prepare(&self.switch).map_err(from_store(Item::Switch))?;
        let written = self.write(CONNECTION, Item::Connection, &text);
        if written.is_err() && !was_there {
            self.take_back_switch()?;
        }
        written
    }

    /// Goes back to off after a first connect that wrote nothing. Not for a
    /// switch that was there before: it may stand for a saved token, and stays
    /// to be seen and disconnected.
    fn take_back_switch(&self) -> Result<(), HubError> {
        delete(&self.switch, Item::Switch)
    }

    /// Deletes the address and token, and only then turns it off, so that a
    /// delete that fails leaves it on to be tried again. The app list stays.
    pub fn disconnect(&self) -> Result<(), HubError> {
        let looked = match self.folder_is_there() {
            // Others can write above, but a hub folder that is still the owner's
            // own has its secrets taken out all the same.
            Err(HubError::Unsafe(Item::Parent, Fault::Writable)) => {
                is_there_and_private(&self.folder, Item::Folder, true)
            }
            looked => looked,
        };
        match looked {
            Ok(false) => return delete(&self.switch, Item::Switch),
            // A folder that is open to others still has its secrets taken out.
            Ok(true) | Err(HubError::Unsafe(_, Fault::Open)) => {}
            // Never through a link, or in someone else's folder. It is turned
            // off all the same, or such a folder would keep it on for good.
            Err(HubError::Unsafe(item, fault)) => {
                delete(&self.switch, Item::Switch)?;
                return Err(HubError::FolderLeft(item, fault));
            }
            Err(error) => return Err(error),
        }
        let connection = self.folder.join(CONNECTION);
        // Also the copy that a cut-off save may have left.
        delete(&file::next_to(&connection), Item::Connection)?;
        let was_link = fs::symlink_metadata(&connection).is_ok_and(|meta| meta.is_symlink());
        delete(&connection, Item::Connection)?;
        let switched_off = delete(&self.switch, Item::Switch);
        // Only the link went, and this is the one time Rook can say so. A switch
        // that would not go fails again on the next try.
        if was_link {
            return Err(HubError::LinkRemoved);
        }
        switched_off
    }

    /// The server's address and token, while one is connected.
    pub fn connection(&self) -> Result<Connection, HubError> {
        let text = self
            .read(CONNECTION, Item::Connection)?
            .ok_or(HubError::Missing)?;
        // The parser's own message can quote the file, so it is dropped.
        let stored: Stored =
            serde_json::from_str(&text).map_err(|_| HubError::Damaged(Item::Connection))?;
        Ok(Connection {
            server: address::server(&stored.address).ok_or(HubError::BadServerAddress)?,
            token: clean_token(stored.token)?,
        })
    }

    /// The text of one of the hub's files, or None if there is none. Every read
    /// comes through here, so none happens while no server is connected.
    pub(super) fn read(&self, name: &str, item: Item) -> Result<Option<String>, HubError> {
        if !self.is_connected() {
            return Err(HubError::NotConnected);
        }
        self.folder_is_there()?;
        let path = self.folder.join(name);
        if !is_there_and_private(&path, item, false)? {
            return Ok(None);
        }
        let io = |error: std::io::Error| HubError::Io(item, error.kind());
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&path)
            .map_err(io)?;
        let mut text = String::new();
        file.take(MAX_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(io)?;
        if text.len() as u64 > MAX_BYTES {
            return Err(HubError::TooLarge(item));
        }
        Ok(Some(text))
    }

    /// Replaces one of the hub's files whole, at 0600 before its text is in it.
    pub(super) fn write(&self, name: &str, item: Item, text: &str) -> Result<(), HubError> {
        if text.len() as u64 > MAX_BYTES {
            return Err(HubError::TooLarge(item));
        }
        self.make_folder()?;
        let path = self.folder.join(name);
        // A link, another user's file or an open one is not replaced.
        is_there_and_private(&path, item, false)?;
        file::replace(&path, text.as_bytes()).map_err(from_store(item))
    }

    /// Whether the hub's folder is there, refusing it when it is not the owner's
    /// alone, and the folder above when `parent_fault` finds it unfit.
    fn folder_is_there(&self) -> Result<bool, HubError> {
        if !is_there(&self.parent, Item::Parent, |meta| {
            parent_fault(meta, file::uid())
        })? {
            return Ok(false);
        }
        is_there_and_private(&self.folder, Item::Folder, true)
    }

    /// Makes the hub's folder at 0700. One that is there must be private already.
    fn make_folder(&self) -> Result<(), HubError> {
        if self.folder_is_there()? {
            return Ok(());
        }
        file::make_dir(&self.parent).map_err(from_store(Item::Parent))?;
        file::make_dir(&self.folder).map_err(from_store(Item::Folder))
    }
}

/// Whether it is there, refusing one that is not the owner's alone.
fn is_there_and_private(path: &Path, item: Item, is_folder: bool) -> Result<bool, HubError> {
    is_there(path, item, |meta| fault(meta, is_folder, file::uid()))
}

/// Whether it is there, refusing one in which `judge` finds a fault. `judge` is
/// given the name itself, not what a link leads to.
fn is_there(
    path: &Path,
    item: Item,
    judge: impl FnOnce(&Metadata) -> Option<Fault>,
) -> Result<bool, HubError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(HubError::Io(item, e.kind())),
    };
    match judge(&meta) {
        Some(fault) => Err(HubError::Unsafe(item, fault)),
        None => Ok(true),
    }
}

/// What is wrong with a file or folder that should be the user `me`'s alone.
/// `meta` is of the name itself, not of what a link leads to.
fn fault(meta: &Metadata, is_folder: bool, me: u32) -> Option<Fault> {
    let is_expected_kind = if is_folder {
        meta.is_dir()
    } else {
        meta.is_file()
    };
    if meta.is_symlink() {
        Some(Fault::Link)
    } else if !is_expected_kind {
        Some(Fault::WrongKind)
    } else if meta.uid() != me {
        Some(Fault::NotYours)
    } else if meta.mode() & 0o077 != 0 {
        Some(Fault::Open)
    } else {
        None
    }
}

/// What is wrong with the folder above the hub's. Others may read it, as other
/// things keep files there, but not write to it: they could swap the hub's.
fn parent_fault(meta: &Metadata, me: u32) -> Option<Fault> {
    match fault(meta, true, me) {
        Some(Fault::Open) => (meta.mode() & 0o022 != 0).then_some(Fault::Writable),
        other => other,
    }
}

fn delete(path: &Path, item: Item) -> Result<(), HubError> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(HubError::Io(item, e.kind())),
        _ => Ok(()),
    }
}

/// The token as it is kept: none, or text that an HTTP header can carry.
fn clean_token(token: Option<String>) -> Result<Option<String>, HubError> {
    let token = token.unwrap_or_default();
    let token = token.trim();
    if !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(HubError::BadToken);
    }
    Ok((!token.is_empty()).then(|| token.to_string()))
}

#[cfg(test)]
pub(super) mod tests;
