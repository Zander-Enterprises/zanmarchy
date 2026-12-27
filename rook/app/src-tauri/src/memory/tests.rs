//! Tests for what the Memory page does and what a chat would get, each on a
//! store in its own temporary folder. The store's own are in store/tests.rs.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::instance::tests::Scratch;
use crate::store::private_files;

const ALPHA: &str = "/home/user/Documents/Projects/alpha";
const BETA: &str = "/home/user/Documents/Projects/beta";

/// A store's folder, which loses the database again when the test ends.
struct Data(Scratch);

impl Data {
    fn new() -> Data {
        Data(Scratch::new())
    }

    fn database(&self) -> PathBuf {
        self.0.root.join("rook/rook.db")
    }

    fn open(&self) -> Store {
        Store::open(&self.database()).unwrap()
    }

    fn memory(&self) -> Memory {
        let path = self.database();
        Memory::new(Box::new(move || Store::open(&path)))
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        for path in private_files(&self.database()) {
            let _ = fs::remove_file(path);
        }
    }
}

fn projects() -> Result<Projects, String> {
    Ok(Projects {
        path: "/home/user/Documents/Projects".into(),
        real: "/home/user/Documents/Projects".into(),
        names: vec!["alpha".into(), "beta".into()],
        left_out: 0,
        picked: Vec::new(),
    })
}

/// The words of each note, sorted.
fn words(notes: &[Note]) -> Vec<&str> {
    let mut words: Vec<_> = notes.iter().map(|note| note.text.0.as_str()).collect();
    words.sort_unstable();
    words
}

/// One note for each place, one of each allowed for the cloud.
fn every_kind(data: &Data) -> Vec<Note> {
    let mut store = data.open();
    for (words, project, cloud) in [
        ("all", None, false),
        ("all cloud", None, true),
        ("alpha", Some(ALPHA), false),
        ("alpha cloud", Some(ALPHA), true),
        ("beta", Some(BETA), false),
        ("beta cloud", Some(BETA), true),
    ] {
        let text = NoteText::new(words).unwrap();
        let id = store.add_note(&text, project.map(Path::new), None).unwrap();
        assert!(store.set_note_cloud(id, cloud, words).unwrap());
    }
    store.notes().unwrap()
}

#[test]
fn a_chat_gets_its_own_places_notes_and_the_cloud_only_allowed_ones() {
    let notes = every_kind(&Data::new());
    let get = |project: Option<&str>, engine| {
        for_chat(notes.clone(), true, project.map(Path::new), engine)
    };

    let local = get(Some(ALPHA), EngineKind::Local);
    assert_eq!(
        words(&local.notes),
        ["all", "all cloud", "alpha", "alpha cloud"]
    );
    assert_eq!(local.held_back, 0);
    let cloud = get(Some(ALPHA), EngineKind::Cloud);
    assert_eq!(words(&cloud.notes), ["all cloud", "alpha cloud"]);
    assert_eq!(cloud.held_back, 2);

    let home = get(None, EngineKind::Local);
    assert_eq!(words(&home.notes), ["all", "all cloud"]);
    let home = get(None, EngineKind::Cloud);
    assert_eq!(words(&home.notes), ["all cloud"]);
    assert_eq!(home.held_back, 1);

    for engine in [EngineKind::Local, EngineKind::Cloud] {
        let off = for_chat(notes.clone(), false, Some(Path::new(ALPHA)), engine);
        assert_eq!(off, Selection::default());
    }
}

#[test]
fn the_page_learns_how_many_notes_a_chat_would_get() {
    let data = Data::new();
    every_kind(&data);
    let memory = data.memory();
    let reach = |is_on, project| memory.reach(is_on, project).unwrap();
    let expected = |local, cloud, held_back| Reach {
        local,
        cloud,
        held_back,
    };
    assert_eq!(reach(true, Some(ALPHA)), expected(4, 2, 2));
    assert_eq!(reach(true, None), expected(2, 1, 1));
    assert_eq!(reach(false, Some(ALPHA)), expected(0, 0, 0));
}

#[test]
fn a_typed_note_goes_everywhere_or_to_a_listed_project() {
    let data = Data::new();
    let memory = data.memory();
    // Everywhere asks for no projects.
    memory.add("all", None, || Err("unused".into())).unwrap();
    memory.add("mine", Some("alpha"), projects).unwrap();

    let view = memory.view(false).unwrap();
    assert!(!view.on);
    assert_eq!(view.limit, LIMIT);
    let mut placed: Vec<_> = view
        .notes
        .iter()
        .map(|note| (note.text.0.as_str(), note.project.as_deref(), note.source))
        .collect();
    placed.sort_by_key(|placed| placed.0);
    assert_eq!(
        placed,
        [
            ("all", None, Source::Typed),
            ("mine", Some(ALPHA), Source::Typed)
        ]
    );
    assert!(!format!("{view:?}").contains("mine"));
}

#[test]
fn a_note_from_a_chat_says_whether_the_chat_is_still_there() {
    let data = Data::new();
    let mut store = data.open();
    let chat = store
        .create_session(&crate::store::Folder::Project(ALPHA.into()), "a")
        .unwrap();
    let text = NoteText::new("kept").unwrap();
    store.add_note(&text, None, Some(chat)).unwrap();
    let source = || data.memory().view(true).unwrap().notes[0].source;
    assert_eq!(source(), Source::Chat);
    store.delete_session(chat).unwrap();
    assert_eq!(source(), Source::ChatGone);
}

#[test]
fn nothing_is_saved_when_the_note_or_its_project_is_refused() {
    let data = Data::new();
    let memory = data.memory();
    for name in ["gamma", "..", "alpha/.."] {
        let said = memory.add("x", Some(name), projects);
        assert_eq!(said, Err(NO_PROJECT.into()), "{name}");
    }
    let said = memory.add("x", Some("alpha"), || Err("no projects".into()));
    assert_eq!(said, Err("no projects".into()));
    assert!(memory.add("  ", None, projects).is_err());
    assert!(memory.add("password: abc", None, projects).is_err());
    assert!(memory.view(true).unwrap().notes.is_empty());
}

#[test]
fn an_edit_and_the_cloud_say_when_they_did_nothing() {
    let data = Data::new();
    let memory = data.memory();
    memory.add("first", None, projects).unwrap();
    let id = memory.view(true).unwrap().notes[0].id;

    let said = memory.edit(id, "token: abc").unwrap_err();
    assert!(!said.contains("abc"), "{said}");
    assert!(memory.edit(id, "").is_err());
    assert_eq!(memory.view(true).unwrap().notes[0].text.0, "first");
    assert_eq!(memory.edit(999, "x"), Err(GONE.into()));
    memory.edit(id, "second").unwrap();
    assert_eq!(memory.view(true).unwrap().notes[0].text.0, "second");

    assert_eq!(memory.set_cloud(id, true, "first"), Err(CHANGED.into()));
    memory.set_cloud(id, true, "second").unwrap();
    assert!(memory.view(true).unwrap().notes[0].cloud);
    memory.set_cloud(id, false, "second").unwrap();
    assert!(!memory.view(true).unwrap().notes[0].cloud);

    memory.delete(id).unwrap();
    memory.delete(id).unwrap();
    assert!(memory.view(true).unwrap().notes.is_empty());
}

#[test]
fn a_store_that_does_not_open_is_said_and_tried_again() {
    let data = Data::new();
    let path = data.database();
    let fails = AtomicBool::new(true);
    let memory = Memory::new(Box::new(move || {
        if fails.swap(false, Ordering::SeqCst) {
            return Err(StoreError::NoDataFolder);
        }
        Store::open(&path)
    }));
    let said = memory.view(true).unwrap_err();
    assert!(said.contains("XDG_DATA_HOME"), "{said}");
    assert!(memory.view(true).is_ok());
}
