//! The app's own settings that are kept between runs, in
//! `$XDG_DATA_HOME/rook/settings.json` at mode 0600.

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};
use tauri::plugin::TauriPlugin;
use tauri::{Manager, State};

use crate::editor::look::Look;
use crate::store::file::{self, DIR_NAME};
use crate::text_size::{NORMAL, STEPS};

const FILE_NAME: &str = "settings.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefs {
    /// Whether the desktop is told of answers. See `notices`.
    pub notify: bool,
    /// In percent, one of `text_size::STEPS`.
    pub text_size: u16,
    /// Whether chats may use and make notes. See `memory`.
    pub memory: bool,
    /// How the editor looks. See `editor::look`.
    pub editor: Look,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            notify: true,
            text_size: NORMAL,
            memory: true,
            editor: Look::default(),
        }
    }
}

/// The settings and their file, which is read when first asked for.
pub struct Store {
    /// None without a data folder: then nothing is kept over a restart.
    file: Option<PathBuf>,
    kept: Mutex<Option<Prefs>>,
}

impl Store {
    pub fn new(file: Option<PathBuf>) -> Store {
        let kept = Mutex::new(None);
        Store { file, kept }
    }

    pub fn now(&self) -> Prefs {
        *self.lock().get_or_insert_with(|| self.load())
    }

    /// Changes the settings. A change that can't be saved holds until Rook
    /// closes, and the error says so.
    pub fn change(&self, change: impl FnOnce(&mut Prefs)) -> Result<Prefs, String> {
        let mut kept = self.lock();
        let prefs = kept.get_or_insert_with(|| self.load());
        change(prefs);
        let prefs = *prefs;
        self.save(prefs).map_err(|why| {
            format!("Rook could not save this, so it holds only until Rook closes: {why}")
        })?;
        Ok(prefs)
    }

    /// A missing or damaged file, or a link, gives the defaults, and so does
    /// each value in it that makes no sense. Memory alone fails to off.
    fn load(&self) -> Prefs {
        let saved = self.file.as_deref().map_or(Saved::Nothing, read);
        let usual = Prefs::default();
        let memory = saved.memory(usual.memory);
        let value = match saved {
            Saved::Settings(value) => value,
            Saved::Nothing | Saved::Broken => Value::Null,
        };
        Prefs {
            notify: value["notify"].as_bool().unwrap_or(usual.notify),
            text_size: value["text_size"]
                .as_u64()
                .and_then(|stored| STEPS.into_iter().find(|step| u64::from(*step) == stored))
                .unwrap_or(usual.text_size),
            memory,
            editor: Look::from_value(&value["editor"]),
        }
    }

    /// Replaces the file whole, so a crash leaves the old one or the new one.
    fn save(&self, prefs: Prefs) -> Result<(), String> {
        let path = self.file.as_deref().ok_or("there is no data folder")?;
        let real = file::prepare(path).map_err(|error| error.to_string())?;
        let text = json!({
            "notify": prefs.notify,
            "text_size": prefs.text_size,
            "memory": prefs.memory,
            "editor": prefs.editor,
        })
        .to_string();
        file::replace(&real, text.as_bytes()).map_err(|error| error.to_string())
    }

    fn lock(&self) -> MutexGuard<'_, Option<Prefs>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What is where the settings file belongs.
enum Saved {
    Nothing,
    /// Something Rook can't read as settings: a link, say, or damaged text.
    Broken,
    Settings(Value),
}

impl Saved {
    /// The owner may have turned memory off in a file that can't be read now, so
    /// only no file, or a sound one that doesn't name it, gives the usual.
    fn memory(&self, usual: bool) -> bool {
        match self {
            Saved::Nothing => usual,
            Saved::Broken => false,
            Saved::Settings(value) => value
                .get("memory")
                .map_or(usual, |saved| saved.as_bool().unwrap_or(false)),
        }
    }
}

fn read(path: &Path) -> Saved {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Saved::Nothing,
        Ok(found) if found.is_file() => {}
        _ => return Saved::Broken,
    }
    let text = fs::read_to_string(path).ok();
    let value = text.and_then(|text| serde_json::from_str::<Value>(&text).ok());
    value
        .filter(Value::is_object)
        .map_or(Saved::Broken, Saved::Settings)
}

/// Where the file lives. `var` reads one environment variable.
fn path(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let data = file::data_home(var).ok()?;
    Some(data.join(DIR_NAME).join(FILE_NAME))
}

/// Holds the settings, for the plugins that go by them.
pub fn plugin<R: tauri::Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-prefs")
        .setup(|app, _| {
            let file = path(|name| std::env::var_os(name));
            app.manage(Arc::new(Store::new(file)));
            Ok(())
        })
        .build()
}

/// Runs a command's work where it may wait.
pub async fn off_main<T: Send + 'static>(
    prefs: State<'_, Arc<Store>>,
    work: impl FnOnce(&Store) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let prefs = Arc::clone(&prefs);
    let done = tauri::async_runtime::spawn_blocking(move || work(&prefs)).await;
    done.unwrap_or_else(|_| Err("Rook made a mistake; try it again".into()))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;
    use crate::instance::tests::Scratch;

    fn off() -> impl FnOnce(&mut Prefs) {
        |prefs| prefs.notify = false
    }

    #[test]
    fn a_change_is_still_there_after_a_restart_in_a_private_file() {
        let scratch = Scratch::new();
        let file = path(|name| (name == "HOME").then(|| scratch.root.clone().into())).unwrap();
        assert_eq!(file, scratch.root.join(".local/share/rook/settings.json"));
        fs::create_dir_all(scratch.root.join(".local/share")).unwrap();

        let store = Store::new(Some(file.clone()));
        assert!(store.now().notify);
        store.change(off()).unwrap();
        assert!(!Store::new(Some(file.clone())).now().notify);
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o7777, 0o600);
    }

    #[test]
    fn memory_is_on_until_it_is_turned_off_and_stays_off() {
        let scratch = Scratch::new();
        let file = scratch.root.join("settings.json");
        let store = Store::new(Some(file.clone()));
        assert!(store.now().memory);
        store.change(|prefs| prefs.memory = false).unwrap();
        assert!(!Store::new(Some(file)).now().memory);
    }

    #[test]
    fn a_broken_file_or_a_link_gives_the_defaults() {
        let scratch = Scratch::new();
        let file = scratch.root.join("settings.json");
        let memory_off = Prefs {
            memory: false,
            ..Prefs::default()
        };
        for broken in ["", "{", "[false]", "true"] {
            fs::write(&file, broken).unwrap();
            let store = Store::new(Some(file.clone()));
            assert_eq!(store.now(), memory_off, "{broken}");
        }
        fs::write(&file, r#"{"notify":"false"}"#).unwrap();
        assert_eq!(Store::new(Some(file.clone())).now(), Prefs::default());
        let other = scratch.root.join("other.json");
        fs::write(&other, r#"{"notify":false}"#).unwrap();
        let link = scratch.root.join("link.json");
        symlink(&other, &link).unwrap();
        assert!(Store::new(Some(link)).now().notify);
    }

    #[test]
    fn memory_is_on_only_with_no_file_or_a_sound_one_that_says_no_other() {
        let scratch = Scratch::new();
        let file = scratch.root.join("settings.json");
        let memory = |path: &Path| Store::new(Some(path.to_path_buf())).now().memory;
        assert!(memory(&file), "no file");
        for (text, is_on) in [
            ("{}", true),
            (r#"{"notify":false}"#, true),
            (r#"{"memory":true}"#, true),
            (r#"{"memory":false}"#, false),
            (r#"{"memory":"true"}"#, false),
            (r#"{"memory":1}"#, false),
            (r#"{"memory":null}"#, false),
            (r#"{"memory":true"#, false),
        ] {
            fs::write(&file, text).unwrap();
            assert_eq!(memory(&file), is_on, "{text}");
        }
        // Not text, so it can't be read.
        fs::write(&file, b"{\"memory\":true}\xff").unwrap();
        assert!(!memory(&file));
        // It can't even be looked at: a file stands where a folder should.
        assert!(!memory(&file.join("settings.json")));
        fs::write(&file, r#"{"memory":true}"#).unwrap();
        let link = scratch.root.join("link.json");
        symlink(&file, &link).unwrap();
        assert!(!memory(&link), "a link to a sound file");
        let dangling = scratch.root.join("dangling.json");
        symlink(scratch.root.join("nowhere"), &dangling).unwrap();
        assert!(!memory(&dangling), "a link to nothing");
        assert!(!memory(&scratch.root), "a folder");
    }

    #[test]
    fn the_editors_look_and_the_other_settings_keep_each_other() {
        let scratch = Scratch::new();
        let file = scratch.root.join("settings.json");
        let chosen = Look::from_value(&json!({"theme": "dim", "wrap": true}));
        let store = Store::new(Some(file.clone()));
        store.change(off()).unwrap();
        store.change(|prefs| prefs.editor = chosen).unwrap();
        store.change(|prefs| prefs.text_size = 150).unwrap();
        let kept = Store::new(Some(file.clone())).now();
        assert_eq!(
            (kept.editor, kept.notify, kept.text_size),
            (chosen, false, 150)
        );

        // A look that makes no sense costs no other setting.
        fs::write(&file, r#"{"notify":false,"editor":7}"#).unwrap();
        let kept = Store::new(Some(file)).now();
        assert_eq!((kept.editor, kept.notify), (Look::default(), false));
    }

    #[test]
    fn what_cannot_be_saved_is_said_and_holds_until_rook_closes() {
        let store = Store::new(None);
        let said = store.change(off()).unwrap_err();
        assert!(said.contains("until Rook closes"), "{said}");
        assert!(!store.now().notify);
    }
}
