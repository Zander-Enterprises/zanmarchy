//! The editor in the app: its commands for the window. The commands only pass
//! on, off the main thread.

use std::sync::Arc;

use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager, State};

use super::compare::{Compared, compare};
use super::marks::LineMarks;
use super::names::Names;
use super::save::SaveAnswer;
use super::{Desk, Editor, Listing, OpenAnswer};
use crate::store::Store;

pub fn plugin<R: tauri::Runtime>() -> TauriPlugin<R> {
    plugin_with(desk)
}

fn plugin_with<R: tauri::Runtime>(
    desk: impl FnOnce(&AppHandle<R>) -> Desk + Send + 'static,
) -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-editor")
        .setup(|app, _| {
            app.manage(Arc::new(Editor::new(desk(app))));
            Ok(())
        })
        .build()
}

fn desk<R: tauri::Runtime>(_app: &AppHandle<R>) -> Desk {
    Desk {
        open_store: Box::new(Store::open_default),
        var: Box::new(|name| std::env::var_os(name)),
    }
}

async fn off_main<T: Send + 'static>(
    editor: State<'_, Arc<Editor>>,
    work: impl FnOnce(&Editor) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let editor = Arc::clone(&editor);
    let done = tauri::async_runtime::spawn_blocking(move || work(&editor)).await;
    done.unwrap_or_else(|_| Err("Rook made a mistake; try it again".into()))
}

/// `Editor::list`.
#[tauri::command]
pub async fn editor_list(
    editor: State<'_, Arc<Editor>>,
    session: i64,
    folder: String,
) -> Result<Listing, String> {
    off_main(editor, move |editor| editor.list(session, &folder)).await
}

/// `Editor::files`.
#[tauri::command]
pub async fn editor_files(editor: State<'_, Arc<Editor>>, session: i64) -> Result<Names, String> {
    off_main(editor, move |editor| editor.files(session)).await
}

/// `compare::compare`.
#[tauri::command]
pub async fn editor_compare(
    editor: State<'_, Arc<Editor>>,
    mine: String,
    disk: String,
) -> Result<Compared, String> {
    off_main(editor, move |_| Ok(compare(&mine, &disk))).await
}

/// `Editor::marks`.
#[tauri::command]
pub async fn editor_marks(
    editor: State<'_, Arc<Editor>>,
    session: i64,
    path: String,
    text: String,
) -> Result<Option<LineMarks>, String> {
    off_main(editor, move |editor| editor.marks(session, &path, &text)).await
}

/// `Editor::open`.
#[tauri::command]
pub async fn editor_open(
    editor: State<'_, Arc<Editor>>,
    session: i64,
    path: String,
    confirmed: Option<String>,
) -> Result<OpenAnswer, String> {
    off_main(editor, move |editor| {
        editor.open(session, &path, confirmed.as_deref())
    })
    .await
}

/// `Editor::set_unsaved`.
#[tauri::command]
pub fn editor_unsaved(editor: State<'_, Arc<Editor>>, count: usize) {
    editor.set_unsaved(count);
}

/// `Editor::save`.
#[tauri::command]
pub async fn editor_save(
    editor: State<'_, Arc<Editor>>,
    session: i64,
    path: String,
    text: String,
    stamp: String,
    confirmed: Option<String>,
) -> Result<SaveAnswer, String> {
    off_main(editor, move |editor| {
        editor.save(session, &path, &text, &stamp, confirmed.as_deref())
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;
    use tauri::test::{mock_builder, mock_context, noop_assets};

    use super::*;
    use crate::editor::tests::Room;
    use crate::tests::{call, main_window};

    #[test]
    fn each_command_does_its_work_for_the_window() {
        let room = Room::new("commands");
        let session = room.project_session();
        room.file(&room.project().join("hello.txt"), "hello\r\n");
        room.file(&room.project().join(".env"), "TOKEN=not-real\n");
        let desk = room.desk();
        let app = mock_builder()
            .plugin(plugin_with(move |_| desk))
            .invoke_handler(tauri::generate_handler![
                crate::editor::app::editor_list,
                crate::editor::app::editor_open,
                crate::editor::app::editor_save,
                crate::editor::app::editor_files,
                crate::editor::app::editor_compare,
                crate::editor::app::editor_marks,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = main_window(&app);

        let listing = call(
            &window,
            "editor_list",
            json!({ "session": session, "folder": "" }),
        )
        .unwrap();
        assert_eq!(listing["cut"], json!(false));
        assert_eq!(listing["entries"][0]["name"], ".env");
        assert_eq!(listing["entries"][1]["name"], "hello.txt");
        assert_eq!(listing["entries"][1]["path"], "hello.txt");
        assert_eq!(listing["entries"][1]["kind"], "file");
        assert!(listing["entries"][1].get("refused").is_none());

        let opened = call(
            &window,
            "editor_open",
            json!({ "session": session, "path": "hello.txt", "confirmed": null }),
        )
        .unwrap();
        assert_eq!(opened["kind"], "text");
        assert_eq!(opened["text"], "hello\r\n");
        assert!(opened["stamp"].is_string());

        let names = call(&window, "editor_files", json!({ "session": session })).unwrap();
        assert_eq!(names["files"], json!([".env", "hello.txt"]));
        assert_eq!(names["cut"], json!(false));

        let compared = call(
            &window,
            "editor_compare",
            json!({ "mine": "a\n", "disk": "b\n" }),
        )
        .unwrap();
        assert_eq!(
            compared,
            json!({ "kind": "marked", "mine": [1], "disk": [1] })
        );

        // No repository here, so nothing to mark and no error.
        let marked = call(
            &window,
            "editor_marks",
            json!({ "session": session, "path": "hello.txt", "text": "x" }),
        )
        .unwrap();
        assert_eq!(marked, json!(null));

        let asked = call(
            &window,
            "editor_open",
            json!({ "session": session, "path": ".env", "confirmed": null }),
        )
        .unwrap();
        assert_eq!(asked["kind"], "ask");
        assert!(asked["file"].is_string());

        let saved = call(
            &window,
            "editor_save",
            json!({
                "session": session,
                "path": "hello.txt",
                "text": "hello again\r\n",
                "stamp": opened["stamp"].clone(),
                "confirmed": null,
            }),
        )
        .unwrap();
        assert_eq!(saved["kind"], "saved");
        assert!(saved["stamp"].is_string());
        assert_eq!(saved["file"], json!(null));
        assert_eq!(
            fs::read_to_string(room.project().join("hello.txt")).unwrap(),
            "hello again\r\n"
        );

        let refused = call(
            &window,
            "editor_open",
            json!({ "session": session, "path": "../x", "confirmed": null }),
        )
        .unwrap_err();
        assert!(refused.to_string().contains(".."), "{refused}");
    }
}
