//! Searching the chats for the window. What is searched for and what is found
//! go to the window and nowhere else.

use std::collections::HashMap;

use serde::Serialize;

use super::Chats;
use super::folders::{TITLE_SOURCE, title};
use super::view::{ChatError, ErrorKind, FolderView, Private};
use crate::store::Folder;
use crate::store::search::Needle;

/// The longest thing to search for, in characters.
const MAX_SEARCH: usize = 200;
/// How many chats one search shows.
const SHOWN: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SearchView {
    /// The one used last first.
    pub found: Vec<FoundView>,
    /// Whether more chats match than are listed.
    pub more: bool,
}

/// One chat that matched, with the piece of it that did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FoundView {
    pub session: i64,
    pub title: Private<String>,
    pub folder: FolderView,
    pub before: Private<String>,
    pub found: Private<String>,
    pub after: Private<String>,
}

/// A folder's name as the list shows it.
fn folder_name(folder: &Folder) -> String {
    match folder {
        Folder::Home(_) => "Home".to_string(),
        Folder::Project(path) => {
            let name = path.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        }
    }
}

impl Chats {
    /// The chats whose title, folder name or messages hold `text`.
    pub fn search(&self, text: &str) -> Result<SearchView, ChatError> {
        if text.chars().count() > MAX_SEARCH {
            let message = format!("search for at most {MAX_SEARCH} characters");
            return Err(ChatError::new(ErrorKind::TooLong, message));
        }
        let Some(needle) = Needle::new(text) else {
            return Ok(SearchView {
                found: Vec::new(),
                more: false,
            });
        };
        let inner = &self.inner;
        let mut now = inner.lock();
        let heading = |session: &crate::store::Session, question: Option<&str>| {
            [
                title(&session.title, question),
                folder_name(&session.folder),
            ]
        };
        let store = now.store(&inner.desk)?;
        let (matches, more) = store.search(&needle, SHOWN, TITLE_SOURCE, heading)?;
        // Looking at the folders may be slow, so without the lock.
        drop(now);
        let mut folders: HashMap<Folder, FolderView> = HashMap::new();
        let found = matches.into_iter().map(|one| {
            let folder = folders
                .entry(one.session.folder)
                .or_insert_with_key(|folder| inner.folder_view(folder));
            FoundView {
                session: one.session.id.0,
                title: Private(title(&one.session.title, one.question.as_deref())),
                folder: folder.clone(),
                before: Private(one.piece.before),
                found: Private(one.piece.found),
                after: Private(one.piece.after),
            }
        });
        Ok(SearchView {
            found: found.collect(),
            more,
        })
    }
}
