//! The size of everything in Rook, set as the zoom of its web view and kept
//! over a restart.

use std::sync::Arc;

use serde::Deserialize;
use tauri::plugin::TauriPlugin;
use tauri::webview::PageLoadEvent;
use tauri::{Manager, Runtime, State, Webview};

use crate::notices::WINDOW;
use crate::prefs::{self, Store};

/// The sizes there are, in percent.
pub const STEPS: [u16; 8] = [80, 90, 100, 110, 125, 150, 175, 200];
pub const NORMAL: u16 = 100;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Larger,
    Smaller,
    Normal,
}

/// The size after `change` of `percent`, which stays at the last step either way.
fn after(percent: u16, change: Change) -> u16 {
    let next = match change {
        Change::Larger => STEPS.into_iter().find(|step| *step > percent),
        Change::Smaller => STEPS.into_iter().rev().find(|step| *step < percent),
        Change::Normal => Some(NORMAL),
    };
    next.unwrap_or(percent)
}

fn zoom<R: Runtime>(webview: &Webview<R>, percent: u16) -> Result<(), String> {
    webview
        .set_zoom(f64::from(percent) / 100.0)
        .map_err(|error| format!("Rook could not change the size: {error}"))
}

/// Gives a page that loads in Rook's own web view the size that is kept.
fn page_load<R: Runtime>(webview: &Webview<R>, event: PageLoadEvent) {
    if event != PageLoadEvent::Started || webview.label() != WINDOW {
        return;
    }
    let percent = webview.state::<Arc<Store>>().now().text_size;
    if let Err(why) = zoom(webview, percent) {
        eprintln!("{why}");
    }
}

/// Needs `prefs::plugin`.
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-text-size")
        .on_page_load(|webview, payload| page_load(webview, payload.event()))
        .build()
}

/// The size now, in percent.
#[tauri::command]
pub async fn text_size(prefs: State<'_, Arc<Store>>) -> Result<u16, String> {
    prefs::off_main(prefs, |prefs| Ok(prefs.now().text_size)).await
}

/// Takes one step and returns the size then.
#[tauri::command]
pub async fn text_size_change<R: Runtime>(
    webview: Webview<R>,
    prefs: State<'_, Arc<Store>>,
    change: Change,
) -> Result<u16, String> {
    prefs::off_main(prefs, move |prefs| {
        // Under the settings' lock, so that two quick presses can't end with the
        // view at the older size. A size that can't be saved still shows.
        let mut shown = Ok(());
        let saved = prefs.change(|prefs| {
            prefs.text_size = after(prefs.text_size, change);
            shown = zoom(&webview, prefs.text_size);
        });
        shown.and(saved).map(|prefs| prefs.text_size)
    })
    .await
}

#[cfg(test)]
mod tests;
