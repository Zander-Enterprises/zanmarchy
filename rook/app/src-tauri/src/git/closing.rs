//! Asks the owner before Rook closes during a push, a merge or the opening of a
//! pull request, or with unsaved editor text. Its tests are in
//! `exchange/tests.rs` and `forge/commands/tests.rs`.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewWindow, WindowEvent};

use super::exchange::{Exchange, Held};
use super::forge::commands::Pulls;
use crate::editor::Editor;

/// Tells the page to ask. The window stays open until the owner answers.
pub const CLOSING_EVENT: &str = "rook://git-closing";

/// How long the page has to call `git_is_pushing` after that event. A page that
/// works does it at once.
const PAGE_LIMIT: Duration = Duration::from_secs(2);

/// Whether the page still reacts when the owner wants to close Rook.
pub(super) struct Closing {
    clock: Box<dyn Fn() -> Instant + Send + Sync>,
    /// When the first close request came that the page has not reacted to.
    unanswered: Mutex<Option<Instant>>,
}

impl Closing {
    pub(super) fn new(clock: impl Fn() -> Instant + Send + Sync + 'static) -> Closing {
        Closing {
            clock: Box::new(clock),
            unanswered: Mutex::default(),
        }
    }

    /// Notes a close request. True if the page has not reacted to one that came
    /// at least `PAGE_LIMIT` before.
    fn is_page_dead(&self) -> bool {
        let now = (self.clock)();
        let first = *self.unanswered().get_or_insert(now);
        now.duration_since(first) >= PAGE_LIMIT
    }

    fn page_answered(&self) {
        *self.unanswered() = None;
    }

    fn unanswered(&self) -> MutexGuard<'_, Option<Instant>> {
        self.unanswered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Only the window's own close request can be held back. A signal ends Rook at
/// once, and `RunEvent::ExitRequested` is left alone.
pub(super) fn ask_first<R: Runtime>(app: &AppHandle<R>, exchange: &Exchange, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    // Without a page nobody can ask, so the window closes as if nothing ran.
    let should_ask = is_sending(app, exchange) || has_unsaved_text(app);
    if !should_ask || exchange.closing.is_page_dead() {
        return;
    }
    if app.emit(CLOSING_EVENT, ()).is_ok() {
        api.prevent_close();
    }
}

/// Whether any file in the editor has unsaved text.
fn has_unsaved_text<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<Arc<Editor>>()
        .is_some_and(|editor| editor.has_unsaved())
}

/// Whether something is on its way to a host.
fn is_sending<R: Runtime>(app: &AppHandle<R>, exchange: &Exchange) -> bool {
    let is_writing_pulls = || {
        app.try_state::<Arc<Pulls>>()
            .is_some_and(|pulls| pulls.sending().is_some())
    };
    exchange.is_pushing() || is_writing_pulls()
}

/// Whether a push still runs, for a question that is open. The page calls it on
/// every `CLOSING_EVENT`, which also shows that it works.
#[tauri::command]
pub fn git_is_pushing(exchange: Held<'_>) -> bool {
    exchange.closing.page_answered();
    exchange.is_pushing()
}

/// The owner's yes: closes the window, and `Exchange::shut` then stops the push.
#[tauri::command]
pub fn git_close_rook<R: Runtime>(window: WebviewWindow<R>) -> Result<(), String> {
    window.destroy().map_err(|error| error.to_string())
}
