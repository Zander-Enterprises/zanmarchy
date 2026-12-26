//! The steps and limits of the size, a broken stored value and the commands.

use std::fs;

use serde_json::{Value, json};
use tauri::test::{mock_builder, mock_context, noop_assets};

use super::*;
use crate::instance::tests::Scratch;
use crate::tests::{call, main_window};

#[test]
fn a_step_goes_to_the_next_size_and_stops_at_each_end() {
    let walk = |change| {
        let mut size = NORMAL;
        let mut seen = Vec::new();
        for _ in 0..6 {
            size = after(size, change);
            seen.push(size);
        }
        seen
    };
    assert_eq!(walk(Change::Larger), [110, 125, 150, 175, 200, 200]);
    assert_eq!(walk(Change::Smaller), [90, 80, 80, 80, 80, 80]);
    assert_eq!(after(200, Change::Normal), NORMAL);
    assert_eq!(after(80, Change::Normal), NORMAL);
}

#[test]
fn a_stored_size_that_is_no_step_is_the_normal_one() {
    let scratch = Scratch::new();
    let file = scratch.root.join("settings.json");
    let broken = [
        "0", "99", "201", "70000", "-125", "125.5", "\"125\"", "null",
    ];
    for value in broken {
        fs::write(&file, format!(r#"{{"text_size":{value}}}"#)).unwrap();
        let store = Store::new(Some(file.clone()));
        assert_eq!(store.now().text_size, NORMAL, "{value}");
    }
    fs::write(&file, r#"{"text_size":125}"#).unwrap();
    assert_eq!(Store::new(Some(file)).now().text_size, 125);
}

#[test]
fn the_window_changes_the_size_and_it_is_still_there_after_a_restart() {
    let scratch = Scratch::new();
    let file = scratch.root.join("rook/settings.json");
    let app = mock_builder()
        .invoke_handler(tauri::generate_handler![
            crate::text_size::text_size,
            crate::text_size::text_size_change,
        ])
        .build(mock_context(noop_assets()))
        .unwrap();
    app.manage(Arc::new(Store::new(Some(file.clone()))));
    let window = main_window(&app);
    let change = |change: &str| {
        let arguments = json!({ "change": change });
        call(&window, "text_size_change", arguments)
    };
    let size = || call(&window, "text_size", json!({}));

    assert_eq!(size(), Ok(json!(100)));
    assert_eq!(change("larger"), Ok(json!(110)));
    assert_eq!(change("larger"), Ok(json!(125)));
    assert_eq!(Store::new(Some(file)).now().text_size, 125);
    assert_eq!(change("normal"), Ok(json!(100)));
    assert_eq!(change("smaller"), Ok(json!(90)));
    assert_eq!(size(), Ok(json!(90)));
    let error = change("200").unwrap_err();
    assert!(
        matches!(&error, Value::String(said) if said.contains("invalid args")),
        "{error}"
    );
}
