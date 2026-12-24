//! "Connect a server" for the window: what it may know and do. Addresses and
//! the token go in; none of them comes back out. The answers are typed in
//! src/lib/hub/protocol.ts.

use std::ffi::OsString;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use tauri::plugin::TauriPlugin;
use tauri::{Manager, Runtime, State, Url};

use super::address;
use super::apps::{App, Icon};
use super::config::Files;
use super::error::HubError;
use crate::confirm::{Action, Confirmations, Dangerous, Refused, State as Seen};

/// What the owner is asked before a disconnect.
const DISCONNECTING: &str = "Disconnect deletes the server's address and API token. \
                             Your app list, with any addresses in it, stays.";
/// `Refused::StateChanged`, which `confirm` words for Git.
const CONNECTED_SINCE: &str = "A server was connected after you were asked; please confirm again.";

/// In Tauri's state.
pub struct Hub {
    files: Result<Files, HubError>,
    confirmations: Confirmations,
    /// One command at a time reads or changes the files. It counts the
    /// connects, so that an older question can be told from a current one.
    turn: Mutex<u64>,
}

/// Whether a server is connected, and whether it can be used.
#[derive(Default, Serialize)]
pub struct Status {
    pub connected: bool,
    pub token_set: bool,
    /// Why the connection can't be used, or why a switch that is there doesn't
    /// count.
    pub problem: Option<String>,
}

/// The question, and the token that the owner's yes carries back. Its words are
/// Rook's own.
#[derive(Serialize)]
pub struct DisconnectQuestion {
    pub description: String,
    pub token: String,
}

/// One app, without its address.
#[derive(Serialize)]
pub struct AppView {
    pub id: String,
    pub name: String,
    pub icon: Icon,
    pub has_address: bool,
    /// Why the address can't be used, such as after the server changed.
    pub problem: Option<String>,
}

impl Hub {
    pub fn new(var: impl Fn(&str) -> Option<OsString>) -> Hub {
        Hub {
            files: Files::find(var),
            confirmations: Confirmations::new(),
            turn: Mutex::new(0),
        }
    }

    /// The files, and the turn that the caller holds while it uses them.
    pub(super) fn files(&self) -> Result<(MutexGuard<'_, u64>, &Files), String> {
        let turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        let files = self.files.as_ref().map_err(HubError::to_string)?;
        Ok((turn, files))
    }
}

impl AppView {
    fn new(app: App, server: &Url) -> AppView {
        let has_address = !app.address.is_empty();
        let is_refused = has_address && address::app(&app.address, server).is_none();
        AppView {
            id: app.id,
            name: app.name,
            icon: app.icon,
            has_address,
            problem: is_refused.then(|| HubError::BadAddress.to_string()),
        }
    }
}

fn text(error: HubError) -> String {
    error.to_string()
}

/// The one question this module asks. After another connect, a yes to it no
/// longer counts.
fn disconnecting(connects: u64) -> (Action, Seen) {
    let action = Action {
        kind: Dangerous::DisconnectServer,
        target: String::new(),
    };
    (action, Seen::new(&[("connects", &connects.to_string())]))
}

/// The status while the switch is on.
fn connected_status(files: &Files) -> Status {
    let connection = files.connection();
    Status {
        connected: true,
        token_set: matches!(&connection, Ok(server) if server.token.is_some()),
        problem: connection.err().map(text),
    }
}

#[tauri::command(async)]
pub fn hub_status(hub: State<'_, Hub>) -> Result<Status, String> {
    // Without a home there is nothing to have connected.
    let Ok((_turn, files)) = hub.files() else {
        return Ok(Status::default());
    };
    match files.switched_on() {
        Ok(true) => Ok(connected_status(files)),
        Ok(false) => Ok(Status::default()),
        // Off all the same, and the owner is told why.
        Err(error) => Ok(Status {
            problem: Some(text(error)),
            ..Status::default()
        }),
    }
}

#[tauri::command(async)]
pub fn hub_connect(
    hub: State<'_, Hub>,
    address: String,
    token: Option<String>,
) -> Result<(), String> {
    let (mut connects, files) = hub.files()?;
    // Counted before it runs: a connect that fails may have changed something.
    *connects += 1;
    files.connect(&address, token).map_err(text)
}

/// The question's token is what `hub_disconnect` wants back, once.
#[tauri::command(async)]
pub fn hub_ask_disconnect(hub: State<'_, Hub>) -> Result<DisconnectQuestion, String> {
    let (connects, files) = hub.files()?;
    let (action, seen) = disconnecting(*connects);
    let question = hub
        .confirmations
        .ask(files.switch(), action, seen, DISCONNECTING.to_string())
        .map_err(|error| error.to_string())?;
    Ok(DisconnectQuestion {
        description: question.description,
        token: question.token,
    })
}

#[tauri::command(async)]
pub fn hub_disconnect(hub: State<'_, Hub>, confirmation: String) -> Result<(), String> {
    let (connects, files) = hub.files()?;
    let (action, seen) = disconnecting(*connects);
    hub.confirmations
        .check(Some(&confirmation), files.switch(), &action, &seen)
        .map_err(|refused| match refused {
            Refused::StateChanged => CONNECTED_SINCE.to_string(),
            other => other.to_string(),
        })?;
    files.disconnect().map_err(text)
}

#[tauri::command(async)]
pub fn hub_apps(hub: State<'_, Hub>) -> Result<Vec<AppView>, String> {
    let (_turn, files) = hub.files()?;
    // Off shows no hub.
    if !files.is_connected() {
        return Ok(Vec::new());
    }
    let server = files.connection().map_err(text)?.server;
    let apps = files.apps().map_err(text)?;
    Ok(apps
        .into_iter()
        .map(|app| AppView::new(app, &server))
        .collect())
}

#[tauri::command(async)]
pub fn hub_app_add(
    hub: State<'_, Hub>,
    name: String,
    icon: Icon,
    address: String,
) -> Result<String, String> {
    let (_turn, files) = hub.files()?;
    files.add_app(&name, icon, &address).map_err(text)
}

/// Without `address` the app keeps the one it has.
#[tauri::command(async)]
pub fn hub_app_edit(
    hub: State<'_, Hub>,
    id: String,
    name: String,
    address: Option<String>,
) -> Result<(), String> {
    let (_turn, files) = hub.files()?;
    files.edit_app(&id, &name, address.as_deref()).map_err(text)
}

#[tauri::command(async)]
pub fn hub_app_remove(hub: State<'_, Hub>, id: String) -> Result<(), String> {
    let (_turn, files) = hub.files()?;
    files.remove_app(&id).map_err(text)
}

pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("rook-hub")
        .setup(|app, _| {
            // Only names the paths; nothing is read before the window asks.
            app.manage(Hub::new(|name| std::env::var_os(name)));
            Ok(())
        })
        .build()
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;

    use serde_json::{Value, json};
    use tauri::WebviewWindow;
    use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};

    use super::super::config::tests::{Home, SERVER, TOKEN};
    use super::super::error::{Fault, Item};
    use super::*;
    use crate::tests::{call, main_window};

    const LIBRARY: &str = "https://hub.example.invalid:8450/library/#lang=eng";

    /// Rook as it is registered, with a hub of the fake home. Tauri keeps the
    /// state it was given first, so the plugin's own, of the real home, is
    /// dropped. That is checked here, before any call can reach a file.
    fn app(home: &Home) -> (tauri::App<MockRuntime>, WebviewWindow<MockRuntime>) {
        let builder = mock_builder().manage(Hub::new(home.0.var(&[])));
        let app = crate::register(builder)
            .build(mock_context(noop_assets()))
            .unwrap();
        let is_fake = app
            .state::<Hub>()
            .files
            .as_ref()
            .is_ok_and(|files| files.switch().starts_with(&home.0.root));
        assert!(is_fake, "the hub is not in the fake home");
        let window = main_window(&app);
        (app, window)
    }

    fn connect(window: &WebviewWindow<MockRuntime>, address: &str) {
        let arguments = json!({ "address": address, "token": TOKEN });
        assert_eq!(call(window, "hub_connect", arguments), Ok(Value::Null));
    }

    fn status(window: &WebviewWindow<MockRuntime>) -> Value {
        call(window, "hub_status", json!({})).unwrap()
    }

    fn apps(window: &WebviewWindow<MockRuntime>) -> Vec<Value> {
        let apps = call(window, "hub_apps", json!({})).unwrap();
        apps.as_array().unwrap().clone()
    }

    fn ask(window: &WebviewWindow<MockRuntime>) -> Value {
        call(window, "hub_ask_disconnect", json!({})).unwrap()
    }

    fn disconnect(window: &WebviewWindow<MockRuntime>, token: &Value) -> Result<Value, Value> {
        call(window, "hub_disconnect", json!({ "confirmation": token }))
    }

    fn off() -> Value {
        json!({ "connected": false, "token_set": false, "problem": null })
    }

    #[test]
    fn the_window_can_call_the_hub() {
        let home = Home::new();
        let (_app, window) = app(&home);
        assert_eq!(status(&window), off());
        connect(&window, SERVER);
        assert!(home.hub().join("connection.json").exists());
        assert_eq!(apps(&window).len(), 6);
        let added = json!({ "name": "Library", "icon": "globe", "address": LIBRARY });
        let id = call(&window, "hub_app_add", added).unwrap();
        let edit = json!({ "id": id, "name": "Shelf", "address": "/shelf/" });
        assert_eq!(call(&window, "hub_app_edit", edit), Ok(Value::Null));
        let remove = json!({ "id": id });
        assert_eq!(call(&window, "hub_app_remove", remove), Ok(Value::Null));
        let question = ask(&window);
        assert_eq!(disconnect(&window, &question["token"]), Ok(Value::Null));
        assert_eq!(status(&window), off());
    }

    #[test]
    fn rook_registers_a_hub() {
        // Built only: no command is called, so no file is read.
        let app = crate::register(mock_builder())
            .build(mock_context(noop_assets()))
            .unwrap();
        assert!(app.try_state::<Hub>().is_some());
    }

    #[test]
    fn a_linked_connection_file_is_explained_with_a_way_out() {
        let linked = json!(
            "~/.config/zanmarchy/hub/connection.json is a link, which Rook does not follow. \
             Delete the link, then connect again. The file it leads to may hold the server's \
             address and token."
        );
        let home = Home::new();
        let (_app, window) = app(&home);
        let connection = home.hub().join("connection.json");
        let elsewhere = home.0.root.join("elsewhere.json");
        home.0.file(&elsewhere, "");
        let link_instead = || {
            fs::remove_file(&connection).unwrap();
            home.0.link(&elsewhere, &connection);
        };
        let delete_the_link = || fs::remove_file(&connection).unwrap();
        let try_to_connect = || {
            let arguments = json!({ "address": SERVER, "token": TOKEN });
            call(&window, "hub_connect", arguments)
        };

        // A first connect fails and leaves Rook off.
        home.put("connection.json", "");
        link_instead();
        assert_eq!(try_to_connect(), Err(linked.clone()));
        assert_eq!(status(&window), off());
        delete_the_link();
        assert_eq!(try_to_connect(), Ok(Value::Null));

        // While connected.
        link_instead();
        assert_eq!(status(&window)["problem"], linked);
        assert_eq!(try_to_connect(), Err(linked.clone()));
        delete_the_link();
        connect(&window, SERVER);
        assert_eq!(status(&window)["problem"], Value::Null);
    }

    #[test]
    fn neither_the_token_nor_an_address_comes_back() {
        let home = Home::new();
        let (_app, window) = app(&home);
        connect(&window, SERVER);
        let added = json!({ "name": "Library", "icon": "books", "address": LIBRARY });
        let id = call(&window, "hub_app_add", added).unwrap();

        let status = status(&window);
        let on = json!({ "connected": true, "token_set": true, "problem": null });
        assert_eq!(status, on);
        let listed = apps(&window);
        let library = json!({
            "id": id, "name": "Library", "icon": "books",
            "has_address": true, "problem": null,
        });
        assert_eq!(listed.last(), Some(&library));
        assert_eq!(listed.len(), 7);
        let elsewhere = "https://shelf.example.invalid/";
        let bad = json!({ "name": "Shelf", "icon": "books", "address": elsewhere });
        let refused = call(&window, "hub_app_add", bad).unwrap_err();
        let spaced = json!({ "address": SERVER, "token": format!("{TOKEN} two") });
        let bad_token = call(&window, "hub_connect", spaced).unwrap_err();
        let question = ask(&window);

        let shown = format!("{status}{listed:?}{refused}{bad_token}{question}");
        for private in [TOKEN, "hub.example.invalid", "/library/", "shelf.example"] {
            assert!(!shown.contains(private), "{private} in {shown}");
        }
    }

    #[test]
    fn a_connection_without_a_token_has_no_problem() {
        let home = Home::new();
        let (_app, window) = app(&home);
        let arguments = json!({ "address": SERVER, "token": null });
        assert_eq!(call(&window, "hub_connect", arguments), Ok(Value::Null));
        let on = json!({ "connected": true, "token_set": false, "problem": null });
        assert_eq!(status(&window), on);
    }

    #[test]
    fn while_off_there_is_no_hub_and_nothing_to_change() {
        let home = Home::new();
        let (_app, window) = app(&home);
        assert!(apps(&window).is_empty());
        for (command, arguments) in [
            (
                "hub_app_add",
                json!({ "name": "a", "icon": "git", "address": "" }),
            ),
            ("hub_app_edit", json!({ "id": "notes", "name": "a" })),
            ("hub_app_remove", json!({ "id": "notes" })),
        ] {
            let error = call(&window, command, arguments).unwrap_err();
            assert_eq!(error, json!("No server is connected."), "{command}");
        }
        assert!(!home.hub().exists());
    }

    #[test]
    fn a_switch_that_does_not_count_says_why() {
        let home = Home::new();
        let (_app, window) = app(&home);
        connect(&window, SERVER);
        let data = home.0.data();
        let switch = data.join("hub-connected");
        let why = |error: HubError| json!({ "connected": false, "token_set": false, "problem": error.to_string() });
        let set_mode = |path: &std::path::Path, mode| {
            fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
        };

        set_mode(&switch, 0o644);
        assert_eq!(
            status(&window),
            why(HubError::Unsafe(Item::Switch, Fault::Open))
        );
        assert!(apps(&window).is_empty());

        set_mode(&data, 0o000);
        let unreadable = status(&window);
        set_mode(&data, 0o700);
        let denied = HubError::Io(Item::Switch, std::io::ErrorKind::PermissionDenied);
        assert_eq!(unreadable, why(denied));

        let elsewhere = home.0.root.join("switch");
        home.0.file(&elsewhere, "");
        fs::remove_file(&switch).unwrap();
        home.0.link(&elsewhere, &switch);
        assert_eq!(
            status(&window),
            why(HubError::Unsafe(Item::Switch, Fault::Link))
        );
    }

    #[test]
    fn another_server_marks_the_addresses_that_no_longer_fit() {
        let home = Home::new();
        let (_app, window) = app(&home);
        connect(&window, SERVER);
        for (id, name, address) in [
            ("notes", "Notes", "/notes/"),
            ("mail", "Mail", "https://hub.example.invalid:8080/"),
        ] {
            let edit = json!({ "id": id, "name": name, "address": address });
            assert_eq!(call(&window, "hub_app_edit", edit), Ok(Value::Null));
        }
        // Only the name: the address stays.
        let rename = json!({ "id": "notes", "name": "Jots" });
        assert_eq!(call(&window, "hub_app_edit", rename), Ok(Value::Null));

        connect(&window, "https://other.example.invalid");
        let listed = apps(&window);
        assert_eq!(listed[0]["name"], json!("Jots"));
        assert_eq!(listed[0]["has_address"], json!(true));
        assert_eq!(listed[0]["problem"], Value::Null);
        assert_eq!(
            listed[1]["problem"],
            json!(HubError::BadAddress.to_string())
        );
        assert_eq!(listed[2]["has_address"], json!(false));
        assert_eq!(listed[2]["problem"], Value::Null);

        let remove = json!({ "id": "mail" });
        assert_eq!(call(&window, "hub_app_remove", remove), Ok(Value::Null));
        assert_eq!(apps(&window).len(), 5);
    }

    #[test]
    fn disconnecting_needs_its_latest_confirmation_once() {
        let home = Home::new();
        let (_app, window) = app(&home);
        connect(&window, SERVER);
        let is_on = || status(&window)["connected"] == json!(true);

        assert!(disconnect(&window, &json!("never given")).is_err());
        let replaced = ask(&window);
        let latest = ask(&window);
        assert_eq!(latest["description"], json!(DISCONNECTING));
        assert!(disconnect(&window, &replaced["token"]).is_err());
        assert!(is_on());
        assert_eq!(disconnect(&window, &latest["token"]), Ok(Value::Null));
        assert!(!is_on());
        assert!(disconnect(&window, &latest["token"]).is_err());
    }

    #[test]
    fn a_question_from_before_a_connect_no_longer_counts() {
        let home = Home::new();
        let (_app, window) = app(&home);
        connect(&window, SERVER);
        let question = ask(&window);
        connect(&window, "https://other.example.invalid");
        let refused = disconnect(&window, &question["token"]);
        assert_eq!(refused, Err(json!(CONNECTED_SINCE)));
        assert!(home.hub().join("connection.json").exists());
        assert_eq!(status(&window)["connected"], json!(true));
    }

    #[test]
    fn a_broken_connection_is_reported_without_its_contents() {
        let home = Home::new();
        let (_app, window) = app(&home);
        connect(&window, SERVER);
        home.put("connection.json", &json!({ "token": TOKEN }).to_string());
        let status = status(&window);
        assert_eq!(status["connected"], json!(true));
        assert_eq!(status["token_set"], json!(false));
        let problem = status["problem"].as_str().unwrap();
        assert!(!problem.is_empty() && !problem.contains(TOKEN), "{problem}");
        let error = call(&window, "hub_apps", json!({})).unwrap_err();
        assert_eq!(error, status["problem"]);
    }

    #[test]
    fn without_a_home_the_hub_is_off() {
        let app = mock_builder()
            .manage(Hub::new(|_| None))
            .invoke_handler(tauri::generate_handler![super::hub_status, super::hub_apps])
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = main_window(&app);
        assert_eq!(status(&window), off());
        let error = call(&window, "hub_apps", json!({})).unwrap_err();
        assert_eq!(error, json!(HubError::NoHome.to_string()));
    }
}
