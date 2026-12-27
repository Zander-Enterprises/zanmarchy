//! What the running Rook does with a request from a second call: keep the
//! `--ask` text until the window takes it, and bring the window forward.
//! The text only fills the message box. Until the owner has pressed Send, the
//! Enter key doesn't send it either, because any program can run `rook --ask`,
//! and a cloud engine must never get a prompt the owner has not seen.

use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::plugin::TauriPlugin;
use tauri::{
    AppHandle, Builder, Emitter, Manager, RunEvent, Runtime, State, WebviewWindow, WindowEvent,
};

use crate::cli::First;

/// Sent to the window when text is waiting; the window then calls `take_asks`.
pub const ASK_EVENT: &str = "rook://ask";

/// The window with the message box.
const MAIN_WINDOW: &str = "main";

/// `--ask` texts that have arrived and that the message box has not taken yet.
#[derive(Default)]
pub struct PendingAsks(Mutex<Pending>);

#[derive(Default)]
struct Pending {
    /// Oldest first.
    texts: Vec<String>,
    /// Rook is closing, so nobody will read another text.
    closing: bool,
}

impl PendingAsks {
    fn lock(&self) -> MutexGuard<'_, Pending> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps the text, if there is any. `false` means Rook is closing and took
    /// nothing.
    fn accept(&self, text: String) -> bool {
        let mut pending = self.lock();
        if pending.closing {
            return false;
        }
        if !text.is_empty() {
            pending.texts.push(text);
        }
        true
    }
}

/// The texts waiting for the message box, each once.
#[tauri::command]
pub fn take_asks(pending: State<'_, PendingAsks>) -> Vec<String> {
    std::mem::take(&mut pending.lock().texts)
}

/// Holds the waiting texts, and refuses more once Rook is closing. A second
/// call then waits for this Rook to be gone and starts the next one.
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-ask")
        .setup(|app, _| {
            app.manage(PendingAsks::default());
            Ok(())
        })
        .on_event(|app, event| match event {
            RunEvent::WindowEvent { label, event, .. } => on_window_event(app, label, event),
            RunEvent::ExitRequested { .. } => refuse_more(app),
            _ => {}
        })
        .build()
}

/// Not on `CloseRequested`: other code can still cancel that, and Rook would
/// then stay open and refuse every request.
fn on_window_event<R: Runtime>(app: &AppHandle<R>, label: &str, event: &WindowEvent) {
    if label == MAIN_WINDOW && matches!(event, WindowEvent::Destroyed) {
        refuse_more(app);
    }
}

fn refuse_more<R: Runtime>(app: &AppHandle<R>) {
    app.state::<PendingAsks>().lock().closing = true;
}

/// Makes the app the running Rook: it starts with the text of its own call,
/// if any, and answers second calls from then on.
pub fn serve<R: Runtime>(builder: Builder<R>, first: First) -> Builder<R> {
    builder.setup(move |app| {
        app.state::<PendingAsks>().accept(first.text);
        let handle = app.handle().clone();
        first
            .instance
            .serve(move |text| deliver(&handle, text, bring_forward));
        Ok(())
    })
}

/// Handles one request from a second call. `false` means it was not taken.
fn deliver<R: Runtime>(
    app: &AppHandle<R>,
    text: String,
    bring_forward: impl FnOnce(&WebviewWindow<R>),
) -> bool {
    // Tauri forgets the window just before it reports `Destroyed`.
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        return false;
    };
    let has_text = !text.is_empty();
    if !app.state::<PendingAsks>().accept(text) {
        return false;
    }
    if has_text {
        // The window may not listen yet; it asks once when it starts.
        let _ = app.emit(ASK_EVENT, ());
    }
    bring_forward(&window);
    true
}

/// Shows the window, restores it if minimised and asks for focus. Where the
/// compositor refuses to hand over focus, the window is still shown.
pub(crate) fn bring_forward<R: Runtime>(window: &WebviewWindow<R>) {
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;

    use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
    use tauri::{App, WebviewWindowBuilder};

    use super::*;

    fn app_without_window() -> App<MockRuntime> {
        mock_builder()
            .plugin(plugin())
            .build(mock_context(noop_assets()))
            .unwrap()
    }

    fn app() -> (App<MockRuntime>, WebviewWindow<MockRuntime>) {
        let app = app_without_window();
        let window = WebviewWindowBuilder::new(&app, MAIN_WINDOW, Default::default())
            .build()
            .unwrap();
        (app, window)
    }

    /// Delivers `text` and says whether it was taken. The window must be
    /// brought forward exactly when it was.
    fn delivered(app: &AppHandle<MockRuntime>, text: &str) -> bool {
        let forward = Cell::new(false);
        let taken = deliver(app, text.into(), |window| {
            assert_eq!(window.label(), MAIN_WINDOW);
            forward.set(true);
        });
        assert_eq!(forward.get(), taken, "brought forward");
        taken
    }

    #[test]
    fn an_ask_waits_for_the_message_box_and_is_taken_once() {
        let (app, _window) = app();
        assert!(delivered(app.handle(), "one\n\"two\""));
        assert!(delivered(app.handle(), "--three"));
        assert_eq!(take_asks(app.state()), ["one\n\"two\"", "--three"]);
        assert!(take_asks(app.state()).is_empty());
    }

    #[test]
    fn a_call_without_text_only_brings_the_window_forward() {
        let (app, _window) = app();
        assert!(delivered(app.handle(), ""));
        assert!(take_asks(app.state()).is_empty());
    }

    #[test]
    fn a_rook_whose_window_is_gone_takes_no_request() {
        let app = app_without_window();
        assert!(!delivered(app.handle(), "too late"));
        assert!(take_asks(app.state()).is_empty());
    }

    // The mock runtime never reports `Destroyed`, so this hands it over.
    #[test]
    fn only_the_main_window_being_destroyed_stops_requests() {
        let (app, _window) = app();
        on_window_event(app.handle(), "other", &WindowEvent::Destroyed);
        on_window_event(app.handle(), MAIN_WINDOW, &WindowEvent::Focused(false));
        assert!(delivered(app.handle(), "in time"));
        on_window_event(app.handle(), MAIN_WINDOW, &WindowEvent::Destroyed);
        assert!(!delivered(app.handle(), "too late"));
        assert_eq!(take_asks(app.state()), ["in time"]);
    }

    #[test]
    fn a_rook_that_is_exiting_takes_no_request() {
        let (app, window) = app();
        let taken = Arc::new(Mutex::new(None));
        let result = Arc::clone(&taken);
        app.run_return(move |handle, event| match event {
            // The last window closing ends the app.
            RunEvent::Ready => window.destroy().unwrap(),
            RunEvent::Exit => {
                // Not through `deliver`, which also looks for the window.
                let late = handle.state::<PendingAsks>().accept("too late".into());
                *result.lock().unwrap() = Some(late);
            }
            _ => {}
        });
        assert_eq!(*taken.lock().unwrap(), Some(false));
    }
}
