//! What can go wrong with the hub, in words for the owner. No error holds text
//! from a file or from the owner, so no message can repeat an address or the
//! token.

use std::fmt;
use std::io::ErrorKind;

use super::apps::MAX_NAME;
use crate::store::StoreError;

/// What a message is about. Never its path on this PC, never its contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Parent,
    Folder,
    Connection,
    Apps,
    Switch,
}

/// Why Rook doesn't trust a file or folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Link,
    WrongKind,
    NotYours,
    /// Others have some access to it.
    Open,
    /// Others can write to it, and so swap what it holds.
    Writable,
    /// Refused by the store's own private-file code.
    Unfit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubError {
    NoHome,
    NotConnected,
    Unsafe(Item, Fault),
    /// Disconnected, without touching what is in a folder that isn't trusted:
    /// the hub's, or the one above it.
    FolderLeft(Item, Fault),
    /// Disconnecting found a link for the connection file: only the link went.
    LinkRemoved,
    /// Connected, but the connection file is gone.
    Missing,
    Damaged(Item),
    TooLarge(Item),
    Io(Item, ErrorKind),
    BadServerAddress,
    /// An `http://` server address with a token, which is never sent over it.
    PlainServerAddress,
    BadAddress,
    BadToken,
    BadName,
    NoSuchApp,
}

impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Item::Parent => "~/.config/zanmarchy",
            Item::Folder => "~/.config/zanmarchy/hub",
            Item::Connection => "~/.config/zanmarchy/hub/connection.json",
            Item::Apps => "~/.config/zanmarchy/hub/apps.json",
            Item::Switch => "the Connect a server setting",
        })
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Fault::Link => "is a link",
            Fault::WrongKind => "is not the plain file or folder it should be",
            Fault::NotYours => "belongs to another user",
            Fault::Open => "is open to other users (a folder needs mode 700, a file 600)",
            Fault::Writable => "is writable by other users (it needs mode 700 or 755)",
            Fault::Unfit => "is not a private file or folder of yours",
        })
    }
}

impl fmt::Display for HubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HubError::NoHome => write!(f, "HOME is not an absolute path"),
            HubError::NotConnected => write!(f, "No server is connected."),
            // With a way out that works whether Rook is on or off.
            HubError::Unsafe(Item::Connection, Fault::Link) => write!(
                f,
                "{} is a link, which Rook does not follow. Delete the link, then enter the \
                 server's address again. The file it leads to may hold the server's address and token.",
                Item::Connection
            ),
            HubError::Unsafe(item, fault) => write!(f, "{item} {fault}; Rook left it alone"),
            HubError::FolderLeft(item, fault) => write!(
                f,
                "Rook is now off. {item} {fault}, so Rook did not touch what it holds: \
                 any address and token saved there are still on disk, so delete them \
                 yourself."
            ),
            HubError::LinkRemoved => write!(
                f,
                "Rook removed the link at {}. The file it led to was not changed and may \
                 still hold the server's address and token, so delete it yourself.",
                Item::Connection
            ),
            HubError::Missing => {
                write!(
                    f,
                    "{} is missing; enter the server's address again",
                    Item::Connection
                )
            }
            HubError::Damaged(item) => write!(f, "{item} is not as Rook writes it"),
            HubError::TooLarge(item) => write!(f, "{item} is larger than Rook reads"),
            HubError::Io(item, kind) => write!(f, "{item}: {kind}"),
            HubError::BadServerAddress => write!(
                f,
                "The server address isn't valid. Use a full https:// or http:// address, \
                 with no path, ? or # after the host."
            ),
            // Begins as the line above, so that the window marks the address field.
            HubError::PlainServerAddress => write!(
                f,
                "The server address isn't valid with an API token. Rook sends an API token \
                 over https:// only. To only open apps over http://, leave the token empty."
            ),
            HubError::BadAddress => write!(
                f,
                "That address isn't valid. Use a path like /jellyfin/ or a full address on the \
                 connected server: only apps hosted there can be added."
            ),
            HubError::BadToken => write!(
                f,
                "The API token isn't valid: it can't hold spaces or unusual characters."
            ),
            HubError::BadName => write!(
                f,
                "An app needs a name of one line and at most {MAX_NAME} characters."
            ),
            HubError::NoSuchApp => write!(f, "That app is not in the list."),
        }
    }
}

impl std::error::Error for HubError {}

/// The store's errors name a full path, so only their kind is kept.
pub(super) fn from_store(item: Item) -> impl Fn(StoreError) -> HubError {
    move |error| match error {
        StoreError::Io { source, .. } => HubError::Io(item, source.kind()),
        _ => HubError::Unsafe(item, Fault::Unfit),
    }
}
