//! Rook's memory (#211): what the Memory page does with the notes, and which
//! notes a chat would get. See docs/rook-memory.md.

pub mod app;
pub mod remember;
mod rules;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::Serialize;

use crate::chat::folders::Projects;
use crate::chat::view::Private;
use crate::store::notes::{Note, NoteId};
use crate::store::{Store, StoreError};

pub use rules::{LIMIT, NoteText};

const GONE: &str = "That note is not there any more.";
const CHANGED: &str = "The note has changed or is gone, so nothing was allowed. Read it again.";
const NO_PROJECT: &str = "That folder is not a project Rook can open, or not any more.";

/// Where the engine that would get the notes runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineKind {
    Local,
    Cloud,
}

/// The notes for one chat.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub notes: Vec<Note>,
    /// How many of this place's notes a cloud engine doesn't get.
    pub held_back: usize,
}

/// The notes for a chat in the project folder `project`, or in Home with none:
/// those for everywhere and that project's own, and for a cloud engine only
/// those the owner allowed. None while memory is off.
pub fn for_chat(
    notes: Vec<Note>,
    is_on: bool,
    project: Option<&Path>,
    engine: EngineKind,
) -> Selection {
    if !is_on {
        return Selection::default();
    }
    let belongs = |note: &Note| {
        let own = note.project.as_deref();
        own.is_none_or(|own| Some(own) == project)
    };
    let (notes, held): (Vec<_>, Vec<_>) = notes
        .into_iter()
        .filter(belongs)
        .partition(|note| engine == EngineKind::Local || note.cloud);
    Selection {
        notes,
        held_back: held.len(),
    }
}

/// Where a note came from, for the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Typed,
    Chat,
    ChatGone,
}

/// One note for the window.
#[derive(Debug, Serialize)]
pub struct NoteView {
    pub id: i64,
    pub text: Private<String>,
    /// The project folder it belongs to; null for everywhere.
    pub project: Option<String>,
    pub source: Source,
    pub cloud: bool,
    pub created_ms: i64,
    pub updated_ms: i64,
}

impl From<Note> for NoteView {
    fn from(note: Note) -> NoteView {
        let source = match note.chat {
            None => Source::Typed,
            Some(_) if note.chat_gone => Source::ChatGone,
            Some(_) => Source::Chat,
        };
        NoteView {
            id: note.id.0,
            text: note.text,
            project: note.project.map(|path| path.display().to_string()),
            source,
            cloud: note.cloud,
            created_ms: note.created_ms,
            updated_ms: note.updated_ms,
        }
    }
}

/// What the Memory page shows.
#[derive(Debug, Serialize)]
pub struct MemoryView {
    pub on: bool,
    /// The longest note, in characters.
    pub limit: usize,
    pub notes: Vec<NoteView>,
}

/// How many notes a chat in one place would get.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Reach {
    pub local: usize,
    pub cloud: usize,
    pub held_back: usize,
}

type OpenStore = Box<dyn Fn() -> Result<Store, StoreError> + Send + Sync>;

/// The notes in the store, which is opened when first needed.
pub struct Memory {
    open_store: OpenStore,
    store: Mutex<Option<Store>>,
}

impl Memory {
    pub fn new(open_store: OpenStore) -> Memory {
        Memory {
            open_store,
            store: Mutex::new(None),
        }
    }

    fn with_store<T>(
        &self,
        work: impl FnOnce(&mut Store) -> Result<T, StoreError>,
    ) -> Result<T, String> {
        let mut kept = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        let store = match &mut *kept {
            Some(store) => store,
            empty => empty.insert((self.open_store)().map_err(|error| error.to_string())?),
        };
        work(store).map_err(|error| error.to_string())
    }

    pub fn view(&self, is_on: bool) -> Result<MemoryView, String> {
        let notes = self.with_store(|store| store.notes())?;
        Ok(MemoryView {
            on: is_on,
            limit: LIMIT,
            notes: notes.into_iter().map(NoteView::from).collect(),
        })
    }

    /// Saves a note the owner typed, for everywhere or for the project of this
    /// name. `projects` lists the projects a chat can work in.
    pub fn add(
        &self,
        text: &str,
        project: Option<&str>,
        projects: impl FnOnce() -> Result<Projects, String>,
    ) -> Result<(), String> {
        let text = NoteText::new(text)?;
        let folder = project
            .map(|name| project_folder(name, projects))
            .transpose()?;
        self.with_store(|store| store.add_note(&text, folder.as_deref(), None))?;
        Ok(())
    }

    pub fn edit(&self, id: i64, text: &str) -> Result<(), String> {
        let text = NoteText::new(text)?;
        let found = self.with_store(|store| store.edit_note(NoteId(id), &text))?;
        found.then_some(()).ok_or_else(|| GONE.into())
    }

    /// Deleting one that is gone already is done.
    pub fn delete(&self, id: i64) -> Result<(), String> {
        self.with_store(|store| store.delete_note(NoteId(id)))?;
        Ok(())
    }

    /// `seen` is the text the owner had in front of them.
    pub fn set_cloud(&self, id: i64, allowed: bool, seen: &str) -> Result<(), String> {
        let set = self.with_store(|store| store.set_note_cloud(NoteId(id), allowed, seen))?;
        set.then_some(()).ok_or_else(|| CHANGED.into())
    }

    /// What a chat in this project folder, or in Home with none, would get.
    pub fn reach(&self, is_on: bool, project: Option<&str>) -> Result<Reach, String> {
        let notes = self.with_store(|store| store.notes())?;
        let project = project.map(Path::new);
        let local = for_chat(notes.clone(), is_on, project, EngineKind::Local);
        let cloud = for_chat(notes, is_on, project, EngineKind::Cloud);
        Ok(Reach {
            local: local.notes.len(),
            cloud: cloud.notes.len(),
            held_back: cloud.held_back,
        })
    }
}

/// The folder a chat in this project is bound to.
fn project_folder(
    name: &str,
    projects: impl FnOnce() -> Result<Projects, String>,
) -> Result<PathBuf, String> {
    let projects = projects()?;
    if !projects.names.iter().any(|listed| listed == name) {
        return Err(NO_PROJECT.into());
    }
    Ok(Path::new(&projects.path).join(name))
}
