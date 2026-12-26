//! The app's own settings that are kept between runs, in
//! `$XDG_DATA_HOME/rook/settings.json` at mode 0600.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};
use tauri::plugin::TauriPlugin;
use tauri::{Manager, State};

use crate::store::file::{self, DIR_NAME};
use crate::text_size::{NORMAL, STEPS};

const FILE_NAME: &str = "settings.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefs {
    /// Whether the desktop is told of answers. See `notices`.
    pub notify: bool,
    /// In percent, one of `text_size::STEPS`.
    pub text_size: u16,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            notify: true,
            text_size: NORMAL,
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
    /// each value in it that makes no sense.
    fn load(&self) -> Prefs {
        let value = self.file.as_deref().and_then(read).unwrap_or(Value::Null);
        let usual = Prefs::default();
        Prefs {
            notify: value["notify"].as_bool().unwrap_or(usual.notify),
            text_size: value["text_size"]
                .as_u64()
                .and_then(|stored| STEPS.into_iter().find(|step| u64::from(*step) == stored))
                .unwrap_or(usual.text_size),
        }
    }

    /// Replaces the file whole, so a crash leaves the old one or the new one.
    fn save(&self, prefs: Prefs) -> Result<(), String> {
        let path = self.file.as_deref().ok_or("there is no data folder")?;
        let real = file::prepare(path).map_err(|error| error.to_string())?;
        let text = json!({ "notify": prefs.notify, "text_size": prefs.text_size }).to_string();
        file::replace(&real, text.as_bytes()).map_err(|error| error.to_string())
    }

    fn lock(&self) -> MutexGuard<'_, Option<Prefs>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn read(path: &Path) -> Option<Value> {
    let is_plain = fs::symlink_metadata(path).is_ok_and(|found| found.is_file());
    let text = is_plain.then(|| fs::read_to_string(path).ok()).flatten()?;
    serde_json::from_str(&text).ok()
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
    fn a_broken_file_or_a_link_gives_the_defaults() {
        let scratch = Scratch::new();
        let file = scratch.root.join("settings.json");
        for broken in ["", "{", "[false]", r#"{"notify":"false"}"#] {
            fs::write(&file, broken).unwrap();
            let store = Store::new(Some(file.clone()));
            assert_eq!(store.now(), Prefs::default(), "{broken}");
        }
        let other = scratch.root.join("other.json");
        fs::write(&other, r#"{"notify":false}"#).unwrap();
        let link = scratch.root.join("link.json");
        symlink(&other, &link).unwrap();
        assert!(Store::new(Some(link)).now().notify);
    }

    #[test]
    fn what_cannot_be_saved_is_said_and_holds_until_rook_closes() {
        let store = Store::new(None);
        let said = store.change(off()).unwrap_err();
        assert!(said.contains("until Rook closes"), "{said}");
        assert!(!store.now().notify);
    }
}
