//! Only the webview labelled `main` reaches Rook's commands and plugins. In the
//! crate, so `cfg(test)` keeps tests off the owner's editor, browser and Trash.

use std::collections::BTreeSet;
use std::fs;
use std::panic::catch_unwind;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tauri::ipc::Origin;
use tauri::test::{MockRuntime, mock_builder};
use tauri::{Context, WebviewWindowBuilder};

use crate::tests::{PAGE, call_from, main_window};

#[path = "../command_list.rs"]
mod command_list;

use command_list::{literal_pattern, permission_name, registered_commands};

const REMOTE_PAGE: &str = "https://example.com";

/// The only permissions of Tauri's own that Rook grants, and their commands.
const CORE: [&str; 2] = ["core:event:allow-listen", "core:event:allow-unlisten"];
const CORE_COMMANDS: [&str; 2] = ["plugin:event|listen", "plugin:event|unlisten"];

/// Rook's own context, with its capabilities and app ACL manifest. Not
/// `mock_context()`: that one has neither, so these tests would prove nothing.
fn context() -> Context<MockRuntime> {
    tauri::generate_context!(test = true)
}

fn registered() -> Vec<String> {
    registered_commands(include_str!("lib.rs"))
}

/// Each file in capabilities/, parsed.
fn capabilities() -> Vec<(PathBuf, Value)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            assert!(
                path.extension()
                    .is_some_and(|extension| extension == "json"),
                "{}: write capabilities as .json files, which these tests read",
                path.display()
            );
            let capability = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            (path, capability)
        })
        .collect()
}

/// Fails naming what to add to `place` and what to remove from it.
#[track_caller]
fn assert_lists(place: &str, listed: &BTreeSet<String>, wanted: &BTreeSet<String>) {
    let missing: Vec<_> = wanted.difference(listed).collect();
    let extra: Vec<_> = listed.difference(wanted).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "{place}: add {missing:?}, remove {extra:?}"
    );
}

#[test]
fn the_manifest_and_the_capabilities_list_exactly_what_rook_grants() {
    let commands: BTreeSet<String> = registered().iter().map(|c| permission_name(c)).collect();

    // The manifest that `context()` is built from. `__app-acl__` is Tauri's
    // name for the app's own.
    let manifests = include_str!(concat!(env!("OUT_DIR"), "/acl-manifests.json"));
    let manifests: Value = serde_json::from_str(manifests).unwrap();
    let manifest: BTreeSet<String> = manifests["__app-acl__"]["permissions"]
        .as_object()
        .expect("Rook has no app ACL manifest")
        .keys()
        .cloned()
        .collect();
    assert_lists("the app ACL manifest", &manifest, &commands);

    let mut wanted = commands;
    wanted.extend(CORE.map(String::from));
    let granted: BTreeSet<String> = capabilities()
        .iter()
        .flat_map(|(_, capability)| capability["permissions"].as_array().unwrap())
        // A scoped entry is an object: kept as its text, so it shows as extra.
        .map(|entry| {
            entry
                .as_str()
                .map_or_else(|| entry.to_string(), String::from)
        })
        .collect();
    assert_lists("capabilities/", &granted, &wanted);
}

// Asks the access list without running a command. It can also ask for another
// webview inside the main window, which the mock runtime can't make.
#[test]
fn each_command_and_listening_are_granted_to_the_main_webview_alone() {
    let mut context = context();
    let authority = context.runtime_authority_mut();
    let remote = Origin::Remote {
        url: REMOTE_PAGE.parse().unwrap(),
    };
    let mut commands = registered();
    commands.extend(CORE_COMMANDS.map(String::from));
    for command in &commands {
        let may = |window: &str, webview: &str, origin: &Origin| {
            authority
                .resolve_access(command, window, webview, origin)
                .is_some()
        };
        assert!(
            may("main", "main", &Origin::Local),
            "`{command}` is not granted to main"
        );
        assert!(
            !may("main", "main", &remote),
            "`{command}` from a remote page"
        );
        for (window, webview) in [("main", "hub-test"), ("hub-test", "hub-test")] {
            for origin in [&Origin::Local, &remote] {
                assert!(
                    !may(window, webview, origin),
                    "`{command}` is granted to {webview} in window {window}, {origin}"
                );
            }
        }
    }
}

// Through Rook's own registration, as a page's call arrives. None of these
// would change anything if it ran.
#[test]
fn the_running_app_refuses_every_other_webview() {
    // A hub without a home, so `hub_apps` could read no file even if let through.
    let builder = mock_builder().manage(crate::hub::commands::Hub::new(|_| None));
    let app = crate::register(builder).build(context()).unwrap();
    let main = main_window(&app);
    let hub = WebviewWindowBuilder::new(&app, "hub-test", Default::default())
        .build()
        .unwrap();

    let version = call_from(&main, PAGE, "app_version", json!({}));
    assert_eq!(version, Ok(json!(env!("CARGO_PKG_VERSION"))));

    for (webview, url) in [(&hub, PAGE), (&hub, REMOTE_PAGE), (&main, REMOTE_PAGE)] {
        for command in [
            "app_version",
            "plugin:event|listen",
            "plugin:event|unlisten",
            "plugin:event|emit",
            "plugin:window|close",
            // It answers with the apps' addresses.
            "hub_apps",
        ] {
            let error = call_from(webview, url, command, json!({}))
                .unwrap_err()
                .to_string();
            let label = webview.label();
            assert!(
                error.contains("not allowed"),
                "{command} from {label} at {url}: {error}"
            );
        }
    }
}

// A capability by window covers every webview in it, a pattern can match a hub
// view's label, and a `remote` entry lets a server's pages call in.
#[test]
fn every_capability_names_the_main_webview_alone() {
    for (path, capability) in capabilities() {
        let shown = path.display();
        assert_eq!(capability["webviews"], json!(["main"]), "{shown}");
        assert!(
            capability.get("windows").is_none(),
            "{shown} names a window"
        );
        assert!(capability.get("remote").is_none(), "{shown} has `remote`");
    }
    // tauri.conf.json can define capabilities too, past the files.
    assert!(context().config().app.security.capabilities.is_empty());
}

/// Every `.rs` file under `folder` but this one, with its text.
fn sources(folder: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(sources(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs")
            && !path.ends_with("acl_tests.rs")
        {
            let code = fs::read_to_string(&path).unwrap();
            found.push((path, code));
        }
    }
    found
}

/// Whether `code` has a `#[tauri::command(rename = ...)]`. `rename_all`, which
/// renames only arguments, is fine.
fn renames_a_command(code: &str) -> bool {
    ["tauri::command(", "#[command("].iter().any(|opening| {
        code.split(opening).skip(1).any(|after| {
            let arguments = after.split_once(")]").map_or(after, |(inside, _)| inside);
            arguments.contains("rename =")
        })
    })
}

// A capability added at run time gets past the checks above, and a renamed
// command is not in the manifest under the name the page calls.
#[test]
fn no_source_adds_a_capability_or_renames_a_command() {
    let sources = sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
    assert!(sources.iter().any(|(path, _)| path.ends_with("src/lib.rs")));
    for (path, code) in sources {
        let shown = path.display();
        for banned in ["add_capability", "CapabilityBuilder"] {
            assert!(!code.contains(banned), "{shown} uses {banned}");
        }
        assert!(!renames_a_command(&code), "{shown} renames a command");
    }

    assert!(renames_a_command(
        r#"#[tauri::command(async, rename = "x")]"#
    ));
    assert!(renames_a_command(r#"#[command(rename = "x")]"#));
    assert!(!renames_a_command(
        r#"#[tauri::command(rename_all = "snake_case")] #[serde(rename = "x")]"#
    ));
}

#[test]
fn glob_characters_in_the_permissions_path_are_taken_literally() {
    assert_eq!(literal_pattern("/a [b]/c*d?"), "/a [[]b[]]/c[*]d[?]");
    assert_eq!(literal_pattern("/a b/!{c}"), "/a b/!{c}");
}

#[test]
fn the_command_list_is_read_whole_or_not_at_all() {
    let source = r"
        builder.invoke_handler(tauri::generate_handler![
            version::app_version, // a note, with a comma and a ])
            git::screen::git_look,
            //
        ])
    ";
    assert_eq!(registered_commands(source), ["app_version", "git_look"]);

    let unreadable = source.replace("version::app_version", "#[cfg(unix)] app_version");
    assert!(catch_unwind(|| registered_commands(&unreadable)).is_err());
    let unclosed = "invoke_handler(tauri::generate_handler![ app_version,";
    assert!(catch_unwind(|| registered_commands(unclosed)).is_err());
    assert!(catch_unwind(|| registered_commands("fn main() {}")).is_err());
}
