//! Memory's commands for the window. They only pass on, off the main thread.

use std::sync::Arc;

use tauri::plugin::TauriPlugin;
use tauri::{Manager, State};

use super::{Memory, MemoryView, Reach};
use crate::chat::Chats;
use crate::prefs;
use crate::store::Store;

/// Holds the notes. Setting it up opens no store.
pub fn plugin<R: tauri::Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-memory")
        .setup(|app, _| {
            app.manage(Arc::new(Memory::new(Box::new(Store::open_default))));
            Ok(())
        })
        .build()
}

async fn off_main<T: Send + 'static>(
    memory: State<'_, Arc<Memory>>,
    work: impl FnOnce(&Memory) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let memory = Arc::clone(&memory);
    let done = tauri::async_runtime::spawn_blocking(move || work(&memory)).await;
    done.unwrap_or_else(|_| Err("Rook made a mistake; try it again".into()))
}

/// `Memory::view`.
#[tauri::command]
pub async fn memory_list(
    memory: State<'_, Arc<Memory>>,
    prefs: State<'_, Arc<prefs::Store>>,
) -> Result<MemoryView, String> {
    let prefs = Arc::clone(&prefs);
    off_main(memory, move |memory| memory.view(prefs.now().memory)).await
}

/// `Memory::add`.
#[tauri::command]
pub async fn memory_add(
    memory: State<'_, Arc<Memory>>,
    chats: State<'_, Arc<Chats>>,
    text: String,
    project: Option<String>,
) -> Result<(), String> {
    let chats = Arc::clone(&chats);
    off_main(memory, move |memory| {
        let projects = || chats.projects().map_err(|error| error.message);
        memory.add(&text, project.as_deref(), projects)
    })
    .await
}

/// `Memory::edit`.
#[tauri::command]
pub async fn memory_edit(
    memory: State<'_, Arc<Memory>>,
    id: i64,
    text: String,
) -> Result<(), String> {
    off_main(memory, move |memory| memory.edit(id, &text)).await
}

/// `Memory::delete`.
#[tauri::command]
pub async fn memory_delete(memory: State<'_, Arc<Memory>>, id: i64) -> Result<(), String> {
    off_main(memory, move |memory| memory.delete(id)).await
}

/// `Memory::set_cloud`.
#[tauri::command]
pub async fn memory_set_cloud(
    memory: State<'_, Arc<Memory>>,
    id: i64,
    allowed: bool,
    seen: String,
) -> Result<(), String> {
    off_main(memory, move |memory| memory.set_cloud(id, allowed, &seen)).await
}

/// `Memory::reach`.
#[tauri::command]
pub async fn memory_reach(
    memory: State<'_, Arc<Memory>>,
    prefs: State<'_, Arc<prefs::Store>>,
    project: Option<String>,
) -> Result<Reach, String> {
    let prefs = Arc::clone(&prefs);
    off_main(memory, move |memory| {
        memory.reach(prefs.now().memory, project.as_deref())
    })
    .await
}

/// Turns memory on or off and keeps that.
#[tauri::command]
pub async fn memory_set_on(prefs: State<'_, Arc<prefs::Store>>, on: bool) -> Result<(), String> {
    prefs::off_main(prefs, move |prefs| {
        prefs.change(|kept| kept.memory = on).map(drop)
    })
    .await
}
