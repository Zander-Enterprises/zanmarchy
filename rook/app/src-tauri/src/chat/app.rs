//! The chat in the app: its commands for the window, and its place in Tauri.
//! The commands only pass on, off the main thread.

use std::sync::Arc;

use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

use super::view::{ChatError, ChatView, ErrorKind};
use super::{Chats, Desk, SAVE_EVERY};
use crate::engines::chosen;
use crate::runtime::Runtime;
use crate::store::Store;

/// Every `ChatEvent` is sent to the window under this name.
pub const CHAT_EVENT: &str = "rook://chat";

/// Holds the chats, and ends them when Rook exits. The store is opened only
/// once the window asks for a conversation, so a damaged one can't keep Rook
/// from opening.
pub fn plugin<R: tauri::Runtime>() -> TauriPlugin<R> {
    plugin_with(desk)
}

fn plugin_with<R: tauri::Runtime>(
    desk: impl FnOnce(&AppHandle<R>) -> Desk + Send + 'static,
) -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-chat")
        .setup(|app, _| {
            app.manage(Arc::new(Chats::new(desk(app))?));
            Ok(())
        })
        .on_event(|app, event| {
            if let RunEvent::Exit = event
                && let Some(chats) = app.try_state::<Arc<Chats>>()
            {
                chats.close();
            }
        })
        .build()
}

fn desk<R: tauri::Runtime>(app: &AppHandle<R>) -> Desk {
    let (for_engine, for_events) = (app.clone(), app.clone());
    Desk {
        open_store: Box::new(Store::open_default),
        engine: Box::new(move |pinned| {
            chosen::for_chat(&for_engine.state::<Arc<Runtime>>(), pinned)
        }),
        var: Box::new(|name| std::env::var_os(name)),
        // Fails only while the window closes, when nobody looks.
        tell: Box::new(move |event| drop(for_events.emit(CHAT_EVENT, event))),
        save_every: SAVE_EVERY,
    }
}

async fn off_main<T: Send + 'static>(
    chats: State<'_, Arc<Chats>>,
    work: impl FnOnce(&Chats) -> Result<T, ChatError> + Send + 'static,
) -> Result<T, ChatError> {
    let chats = Arc::clone(&chats);
    let done = tauri::async_runtime::spawn_blocking(move || work(&chats)).await;
    done.unwrap_or_else(|_| {
        let message = "Rook made a mistake; try it again";
        Err(ChatError::new(ErrorKind::Internal, message))
    })
}

/// `Chats::open`.
#[tauri::command]
pub async fn chat_open(
    chats: State<'_, Arc<Chats>>,
    session: Option<i64>,
) -> Result<ChatView, ChatError> {
    off_main(chats, move |chats| chats.open(session)).await
}

/// `Chats::send`.
#[tauri::command]
pub async fn chat_send(
    chats: State<'_, Arc<Chats>>,
    session: i64,
    text: String,
) -> Result<i64, ChatError> {
    off_main(chats, move |chats| chats.send(session, text)).await
}

/// `Chats::retry`.
#[tauri::command]
pub async fn chat_retry(chats: State<'_, Arc<Chats>>, session: i64) -> Result<i64, ChatError> {
    off_main(chats, move |chats| chats.retry(session)).await
}

/// `Chats::stop`.
#[tauri::command]
pub async fn chat_stop(
    chats: State<'_, Arc<Chats>>,
    session: i64,
    answer: i64,
) -> Result<bool, ChatError> {
    off_main(chats, move |chats| Ok(chats.stop(session, answer))).await
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::mpsc;
    use std::time::Duration;

    use serde_json::{Value, json};
    use tauri::test::{mock_builder, mock_context, noop_assets};
    use tauri::{Listener, WebviewWindowBuilder};

    use super::super::tests::Room;
    use super::super::tests::engine::Does;
    use super::*;
    use crate::store::Progress;
    use crate::tests::{call, main_window};

    /// One call of each command that works, as the window makes it.
    #[test]
    fn each_command_does_its_work_for_the_window() {
        let room = Room::new("commands");
        room.stage.plays([Does::Say("half"), Does::Wait]);
        let id = room.session();
        let desk = room.desk();
        let app = mock_builder()
            .plugin(plugin_with(move |_| desk))
            .invoke_handler(tauri::generate_handler![
                crate::chat::app::chat_open,
                crate::chat::app::chat_send,
                crate::chat::app::chat_retry,
                crate::chat::app::chat_stop,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = main_window(&app);
        let send = json!({ "session": id, "text": "hello" });
        let answer = call(&window, "chat_send", send).unwrap();
        let stop = json!({ "session": id, "answer": answer });
        assert_eq!(call(&window, "chat_stop", stop), Ok(json!(true)));
        room.stage.plays([Does::Say("whole"), Does::Done(None)]);
        let again = call(&window, "chat_retry", json!({ "session": id })).unwrap();
        assert_ne!(again, answer);
        let view = call(&window, "chat_open", json!({ "session": id })).unwrap();
        assert_eq!(view["messages"][0]["text"], "hello");
        assert_eq!(view["messages"][1]["state"], "stopped");
        assert_eq!(view["messages"][2]["id"], again);
        // The session used last.
        let last = call(&window, "chat_open", json!({})).unwrap();
        assert_eq!(last["session"], id);
    }

    /// Runs an app until its window closes in the middle of an answer.
    #[test]
    fn events_reach_the_window_and_an_exit_ends_the_answer() {
        let room = Room::new("app");
        room.stage.plays([Does::Say("half"), Does::Wait]);
        let id = room.session();
        let (seen, events) = mpsc::channel::<Value>();
        let desk = room.desk();
        let app = mock_builder()
            .plugin(plugin_with(move |app| {
                let app = app.clone();
                Desk {
                    tell: Box::new(move |event| app.emit(CHAT_EVENT, event).unwrap()),
                    ..desk
                }
            }))
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        // The name the window listens for, as docs/rook-chat.md has it.
        app.listen_any("rook://chat", move |event| {
            // Nobody waits for the last event, sent as the app exits.
            let _ = seen.send(serde_json::from_str(event.payload()).unwrap());
        });
        let told = Arc::new(Mutex::new(Vec::new()));
        let result = Arc::clone(&told);
        app.run_return(move |app, event| {
            if let RunEvent::Ready = event {
                let chats = app.state::<Arc<Chats>>();
                chats.send(id, "hello".into()).unwrap();
                for _ in 0..2 {
                    let event = events.recv_timeout(Duration::from_secs(10));
                    result.lock().unwrap().extend(event);
                }
                // The last window closing ends the app.
                window.destroy().unwrap();
            }
        });
        let told = told.lock().unwrap();
        let types: Vec<_> = told.iter().map(|event| &event["type"]).collect();
        assert_eq!(types, ["started", "text"]);
        let last = room.saved(id).pop().unwrap();
        assert_eq!(last.state, Progress::Stopped);
        assert_eq!(last.content, "half");
        assert_eq!(last.problem.as_deref(), Some("Rook was closed"));
    }
}
