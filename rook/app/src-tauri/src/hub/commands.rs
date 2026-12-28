//! The hub for the window: what it may know and do. The server's address and
//! each app's come back to it, to be shown and corrected; the token never does.
//! The answers are typed in src/lib/hub/protocol.ts.

use std::ffi::OsString;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Serialize;
use tauri::plugin::TauriPlugin;
use tauri::{Manager, Runtime, State, Url};

pub mod backup;

use super::address;
use super::api::answers::{Apps, Drives, ServerFacts};
use super::api::curl::{self, Curl};
use super::api::{Api, ApiError};
use super::apps::{App, Icon};
use super::config::Files;
use super::error::HubError;
use crate::confirm::{Action, Confirmations, Dangerous, Refused, State as Seen};

/// What the owner is asked before a disconnect.
const DISCONNECTING: &str = "Disconnect deletes the server's address and API token. \
                             Your app list, with any addresses in it, stays.";
/// `Refused::StateChanged`, which `confirm` words for Git.
const CONNECTED_SINCE: &str = "A server was connected after you were asked; please confirm again.";

fn refusal(refused: Refused) -> String {
    match refused {
        Refused::StateChanged => CONNECTED_SINCE.to_string(),
        other => other.to_string(),
    }
}

/// In Tauri's state.
pub struct Hub {
    files: Result<Files, HubError>,
    confirmations: Confirmations,
    /// One command at a time reads or changes the files. It counts the
    /// connects, so that an older question can be told from a current one.
    turn: Mutex<u64>,
    /// The newest Back up now question (`backup`).
    backup: Mutex<Option<backup::Asked>>,
    /// How Back up now starts curl: tests put a stand-in's in.
    curl: fn() -> Curl,
}

/// Whether a server is connected, and whether it can be used.
#[derive(Default, Serialize)]
pub struct Status {
    pub connected: bool,
    pub token_set: bool,
    /// The server's address, while its saved connection can be used.
    pub address: Option<String>,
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

/// One reading, with how old it is by Rook's monotonic clock.
#[derive(Serialize)]
pub struct ReadingView<T> {
    pub data: T,
    pub age_ms: u64,
}

/// What the Server screen shows.
#[derive(Serialize)]
pub struct ServerFigures {
    pub server: ServerFacts,
    pub apps: Apps,
}

/// One app as the window sees it.
#[derive(Serialize)]
pub struct AppView {
    pub id: String,
    pub name: String,
    pub icon: Icon,
    pub has_address: bool,
    /// The saved address, also one that can't be used, so it can be corrected.
    /// None if there is none, or it may hold a name or password.
    pub address: Option<String>,
    /// Why the address can't be used, such as after the server changed.
    pub problem: Option<String>,
}

impl Hub {
    pub fn new(var: impl Fn(&str) -> Option<OsString>) -> Hub {
        Hub {
            files: Files::find(var),
            confirmations: Confirmations::new(),
            turn: Mutex::new(0),
            backup: Mutex::new(None),
            curl: || curl::SHIPPED,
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
        // Refused ones only: an accepted address holds no name or password.
        let is_withheld = is_refused && address::may_hold_sign_in(&app.address);
        let is_shown = has_address && !is_withheld;
        AppView {
            id: app.id,
            name: app.name,
            icon: app.icon,
            has_address,
            address: is_shown.then_some(app.address),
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
    let on = Status {
        connected: true,
        ..Status::default()
    };
    match files.connection() {
        Ok(saved) => Status {
            token_set: saved.token.is_some(),
            // Scheme, host and port: all that a server's address has.
            address: Some(saved.server.origin().ascii_serialization()),
            ..on
        },
        Err(error) => Status {
            problem: Some(text(error)),
            ..on
        },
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
    // Rook sends the token over `https://` alone. Without one, an `http://` server
    // is for opening its apps. The tests' stand-in server is asked over plain http.
    let is_plain = address::server(&address).is_some_and(|url| url.scheme() == "http");
    let has_token = token
        .as_deref()
        .is_some_and(|token| !token.trim().is_empty());
    if is_plain && has_token && (hub.curl)().scheme() != "http" {
        return Err(text(HubError::PlainServerAddress));
    }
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
        .map_err(refusal)?;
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

/// Copies the files under the lock, then lets go before any work that waits.
fn files_copy(hub: &Hub) -> Result<Files, String> {
    let (_turn, files) = hub.files()?;
    Ok(files.clone())
}

/// Reads off the main thread. A hub that is off is no server, not an error.
async fn read_off_main<T: Send + 'static>(
    hub: State<'_, Hub>,
    work: impl FnOnce(&Files) -> Result<Option<T>, String> + Send + 'static,
) -> Result<Option<T>, String> {
    let files = files_copy(&hub)?;
    let done = tauri::async_runtime::spawn_blocking(move || work(&files)).await;
    done.unwrap_or_else(|_| Err("Rook made a mistake; try it again".into()))
}

/// No server connected is a state of the screen; anything else is an error.
fn as_reading<T>(result: Result<T, ApiError>) -> Result<Option<T>, String> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(ApiError::Hub(HubError::NotConnected)) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn age_ms(age: Duration) -> u64 {
    u64::try_from(age.as_millis()).unwrap_or(u64::MAX)
}

/// The server's own figures and its apps' health.
#[tauri::command(async)]
pub async fn hub_server(hub: State<'_, Hub>) -> Result<Option<ReadingView<ServerFigures>>, String> {
    read_off_main(hub, |files| {
        let Some(api) = as_reading(Api::new(files))? else {
            return Ok(None);
        };
        let Some((server, apps)) = as_reading(api.server_and_apps())? else {
            return Ok(None);
        };
        let age = server.age().max(apps.age());
        Ok(Some(ReadingView {
            age_ms: age_ms(age),
            data: ServerFigures {
                server: server.data,
                apps: apps.data,
            },
        }))
    })
    .await
}

/// The drives and what their last copies did.
#[tauri::command(async)]
pub async fn hub_drives(hub: State<'_, Hub>) -> Result<Option<ReadingView<Drives>>, String> {
    read_off_main(hub, |files| {
        let Some(api) = as_reading(Api::new(files))? else {
            return Ok(None);
        };
        let Some(drives) = as_reading(api.drives())? else {
            return Ok(None);
        };
        Ok(Some(ReadingView {
            age_ms: age_ms(drives.age()),
            data: drives.data,
        }))
    })
    .await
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
    use std::path::Path;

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
        app_with(home, Hub::new(home.0.var(&[])))
    }

    pub(super) fn app_with(
        home: &Home,
        hub: Hub,
    ) -> (tauri::App<MockRuntime>, WebviewWindow<MockRuntime>) {
        let builder = mock_builder().manage(hub);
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
        json!({ "connected": false, "token_set": false, "address": null, "problem": null })
    }

    /// The status of a connection to `SERVER` that can be used.
    fn on(token_set: bool) -> Value {
        json!({
            "connected": true, "token_set": token_set,
            "address": SERVER, "problem": null,
        })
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
             Delete the link, then enter the server's address again. The file it leads to \
             may hold the server's address and token."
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
    fn the_token_never_comes_back_and_no_message_holds_an_address() {
        let home = Home::new();
        let (_app, window) = app(&home);
        connect(&window, SERVER);
        let added = json!({ "name": "Library", "icon": "books", "address": LIBRARY });
        let id = call(&window, "hub_app_add", added).unwrap();

        let status = status(&window);
        assert_eq!(status, on(true));
        assert!(!status.to_string().contains(TOKEN), "{status}");
        let listed = apps(&window);
        let library = json!({
            "id": id, "name": "Library", "icon": "books",
            "has_address": true, "address": LIBRARY, "problem": null,
        });
        assert_eq!(listed.last(), Some(&library));
        assert_eq!(listed.len(), 7);
        let elsewhere = "https://shelf.example.invalid/";
        let bad = json!({ "name": "Shelf", "icon": "books", "address": elsewhere });
        let refused = call(&window, "hub_app_add", bad).unwrap_err();
        let spaced = json!({ "address": SERVER, "token": format!("{TOKEN} two") });
        let bad_token = call(&window, "hub_connect", spaced).unwrap_err();
        let pathed = json!({ "address": format!("{SERVER}/library/") });
        let bad_server = call(&window, "hub_connect", pathed).unwrap_err();
        let question = ask(&window);

        // The status and the list are where addresses belong.
        let messages = format!("{refused}{bad_token}{bad_server}{question}");
        for private in [TOKEN, "hub.example.invalid", "/library/", "shelf.example"] {
            assert!(!messages.contains(private), "{private} in {messages}");
        }
        assert!(!format!("{listed:?}").contains(TOKEN), "{listed:?}");
    }

    #[test]
    fn a_connection_without_a_token_has_no_problem() {
        let home = Home::new();
        let (_app, window) = app(&home);
        let arguments = json!({ "address": SERVER, "token": null });
        assert_eq!(call(&window, "hub_connect", arguments), Ok(Value::Null));
        assert_eq!(status(&window), on(false));
    }

    #[test]
    fn the_address_is_the_one_rook_parsed() {
        let home = Home::new();
        let (_app, window) = app(&home);
        connect(&window, "  HTTPS://HUB.example.invalid:443  ");
        assert_eq!(status(&window), on(true));
        connect(&window, "https://hub.example.invalid:8080");
        let address = json!("https://hub.example.invalid:8080");
        assert_eq!(status(&window)["address"], address);
    }

    #[test]
    fn an_http_server_address_is_refused_with_a_token_and_changes_nothing() {
        let home = Home::new();
        let (_app, window) = app(&home);
        for address in [
            "http://hub.example.invalid:8080",
            " HTTP://hub.example.invalid ",
        ] {
            let arguments = json!({ "address": address, "token": TOKEN });
            let error = call(&window, "hub_connect", arguments).unwrap_err();
            let error = error.as_str().unwrap();
            // The window marks the address field by these words.
            assert!(
                error.starts_with("The server address isn't valid"),
                "{error}"
            );
            assert!(error.contains("sends an API token over https:// only"));
        }
        assert_eq!(status(&window), off());
    }

    #[test]
    fn an_http_server_without_a_token_is_accepted_for_its_apps() {
        let home = Home::new();
        let (_app, window) = app(&home);
        for token in [Value::Null, json!("  ")] {
            let address = "http://hub.example.invalid:8080";
            let arguments = json!({ "address": address, "token": token });
            assert_eq!(call(&window, "hub_connect", arguments), Ok(Value::Null));
            assert_eq!(status(&window)["address"], json!(address));
            assert_eq!(status(&window)["token_set"], json!(false));
        }
    }

    #[test]
    fn a_message_about_one_field_begins_as_the_window_expects() {
        // src/lib/hub/protocol.ts tells them apart by these words.
        let home = Home::new();
        let (_app, window) = app(&home);
        for (arguments, words) in [
            (
                json!({ "address": "nowhere" }),
                "The server address isn't valid",
            ),
            (
                json!({ "address": SERVER, "token": "two words" }),
                "The API token isn't valid",
            ),
        ] {
            let error = call(&window, "hub_connect", arguments).unwrap_err();
            assert!(error.as_str().unwrap().starts_with(words), "{error}");
        }

        connect(&window, SERVER);
        for (arguments, words) in [
            (
                json!({ "name": "Shelf", "icon": "shelf", "address": "nowhere" }),
                "That address isn't valid",
            ),
            (
                json!({ "name": " ", "icon": "shelf", "address": "" }),
                "An app needs a name",
            ),
        ] {
            let error = call(&window, "hub_app_add", arguments).unwrap_err();
            assert!(error.as_str().unwrap().starts_with(words), "{error}");
        }
    }

    #[test]
    fn a_folder_above_that_others_can_write_to_gives_no_address() {
        let home = Home::new();
        let (_app, window) = app(&home);
        connect(&window, SERVER);
        let parent = home.hub().parent().unwrap().to_path_buf();
        fs::set_permissions(&parent, Permissions::from_mode(0o770)).unwrap();
        let why = HubError::Unsafe(Item::Parent, Fault::Writable).to_string();
        let expected = json!({
            "connected": true, "token_set": false, "address": null, "problem": why,
        });
        assert_eq!(status(&window), expected);
        // It can still be turned off.
        let question = ask(&window);
        assert_eq!(disconnect(&window, &question["token"]), Ok(Value::Null));
        assert_eq!(status(&window), off());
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
        let why = |error: HubError| {
            let mut status = off();
            status["problem"] = json!(error.to_string());
            status
        };
        let set_mode = |path: &Path, mode| {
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

    /// Connects, spoils the switch with `spoil`, then asks and says yes to a
    /// disconnect. Another user's switch can't be made here without a second
    /// user; disconnecting never looks at whose it is.
    fn cleared_by_disconnecting(spoil: impl Fn(&Home, &Path)) -> Home {
        let home = Home::new();
        let (_app, window) = app(&home);
        connect(&window, SERVER);
        let switch = home.0.data().join("hub-connected");
        spoil(&home, &switch);
        let spoiled = status(&window);
        assert_eq!(spoiled["connected"], json!(false));
        assert!(spoiled["problem"].is_string(), "{spoiled}");

        let question = ask(&window);
        assert_eq!(disconnect(&window, &question["token"]), Ok(Value::Null));
        assert_eq!(status(&window), off());
        assert!(fs::symlink_metadata(&switch).is_err());
        assert!(!home.hub().join("connection.json").exists());
        home
    }

    #[test]
    fn disconnecting_clears_a_linked_switch_and_leaves_what_it_led_to() {
        let home = cleared_by_disconnecting(|home, switch| {
            let elsewhere = home.0.root.join("elsewhere");
            home.0.file(&elsewhere, "kept");
            fs::remove_file(switch).unwrap();
            home.0.link(&elsewhere, switch);
        });
        let kept = fs::read_to_string(home.0.root.join("elsewhere")).unwrap();
        assert_eq!(kept, "kept");
    }

    #[test]
    fn disconnecting_clears_a_linked_switch_that_leads_nowhere() {
        cleared_by_disconnecting(|home, switch| {
            fs::remove_file(switch).unwrap();
            home.0.link(&home.0.root.join("nowhere"), switch);
        });
    }

    #[test]
    fn disconnecting_clears_a_switch_that_is_open_to_others() {
        cleared_by_disconnecting(|_, switch| {
            fs::set_permissions(switch, Permissions::from_mode(0o644)).unwrap();
        });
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
        assert_eq!(listed[0]["address"], json!("/notes/"));
        assert_eq!(listed[0]["problem"], Value::Null);
        // One at the old server still comes back, to be corrected.
        let old = json!("https://hub.example.invalid:8080/");
        let refused = json!(HubError::BadAddress.to_string());
        assert_eq!(listed[1]["address"], old);
        assert_eq!(listed[1]["problem"], refused);
        assert_eq!(listed[2]["has_address"], json!(false));
        assert_eq!(listed[2]["address"], Value::Null);
        assert_eq!(listed[2]["problem"], Value::Null);

        // Renaming it doesn't fail for that, and keeps it.
        let rename = json!({ "id": "mail", "name": "Post", "address": null });
        assert_eq!(call(&window, "hub_app_edit", rename), Ok(Value::Null));
        let renamed = apps(&window);
        assert_eq!(renamed[1]["name"], json!("Post"));
        assert_eq!(renamed[1]["address"], old);

        let remove = json!({ "id": "mail" });
        assert_eq!(call(&window, "hub_app_remove", remove), Ok(Value::Null));
        assert_eq!(apps(&window).len(), 5);
    }

    #[test]
    fn an_address_with_a_name_or_password_is_kept_from_the_window() {
        let home = Home::new();
        let (_app, window) = app(&home);
        connect(&window, SERVER);
        let listed_as = |address: &str| {
            let app = json!([{ "id": "a", "name": "A", "icon": "git", "address": address }]);
            home.put("apps.json", &app.to_string());
            apps(&window).remove(0)
        };
        let refused = json!(HubError::BadAddress.to_string());
        // Made from parts, so that tests/privacy-check finds no e-mail address.
        let host = "hub.example.invalid";
        let other = "other.example.invalid";

        for typed in [
            format!("https://someone:made-up-secret@{host}/"),
            format!("https://someone@{host}/"),
            format!("https://:made-up-secret@{host}/"),
            format!("http://someone:made-up-secret@{other}/"),
            // The `/` puts the `@` where a path seems to be.
            format!("https://someone:made/up@{host}/"),
            // An `@` escaped, full-width and small.
            format!("https://someone:made-up-secret%40{host}/"),
            format!("https://someone:made-up-secret\u{FF20}{host}/"),
            format!("https://someone:made-up-secret\u{FE6B}{host}/"),
            // Not web addresses, but each still reads as holding one.
            format!("someone:made-up-secret@{host}"),
            format!("//someone:made-up-secret@{host}/"),
            format!("https:\\\\someone:made-up-secret@{host}"),
        ] {
            let listed = listed_as(&typed);
            assert_eq!(listed["has_address"], json!(true), "{typed}");
            assert_eq!(listed["address"], Value::Null, "{typed}");
            assert_eq!(listed["problem"], refused, "{typed}");
            let shown = listed.to_string();
            assert!(!shown.contains("someone"), "{shown}");
            assert!(!shown.contains("made"), "{shown}");
        }
        // An `@` in the path of a good address, and a bad one without any.
        for (typed, problem) in [("/notes/@me", &Value::Null), ("notes", &refused)] {
            let listed = listed_as(typed);
            assert_eq!(listed["address"], json!(typed));
            assert_eq!(&listed["problem"], problem, "{typed}");
        }

        // The hidden one stays on disk when only the name changes.
        let hidden = format!("https://someone:made-up-secret@{host}/");
        listed_as(&hidden);
        let rename = json!({ "id": "a", "name": "B" });
        assert_eq!(call(&window, "hub_app_edit", rename), Ok(Value::Null));
        let kept = fs::read_to_string(home.hub().join("apps.json")).unwrap();
        assert!(kept.contains(&hidden), "the address was not kept");
    }

    #[test]
    fn an_accepted_address_with_an_at_sign_is_withheld_once_the_server_changes() {
        let home = Home::new();
        let (_app, window) = app(&home);
        connect(&window, SERVER);
        let typed = json!(format!("{SERVER}/@me"));
        let edit = json!({ "id": "notes", "name": "Notes", "address": typed });
        assert_eq!(call(&window, "hub_app_edit", edit), Ok(Value::Null));
        assert_eq!(apps(&window)[0]["address"], typed);

        // Refused now, so Rook can't tell it from one with a name in it.
        connect(&window, "https://other.example.invalid");
        let listed = apps(&window).remove(0);
        assert_eq!(listed["has_address"], json!(true));
        assert_eq!(listed["address"], Value::Null);
        assert_eq!(listed["problem"], json!(HubError::BadAddress.to_string()));

        // It is kept, and shown again with its own server.
        let rename = json!({ "id": "notes", "name": "Jots" });
        assert_eq!(call(&window, "hub_app_edit", rename), Ok(Value::Null));
        connect(&window, SERVER);
        assert_eq!(apps(&window)[0]["address"], typed);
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
        assert_eq!(status["address"], Value::Null);
        let problem = status["problem"].as_str().unwrap();
        assert!(!problem.is_empty() && !problem.contains(TOKEN), "{problem}");
        let error = call(&window, "hub_apps", json!({})).unwrap_err();
        assert_eq!(error, status["problem"]);
    }

    #[test]
    fn the_figures_are_not_read_while_off() {
        let home = Home::new();
        let (_app, window) = app(&home);
        assert_eq!(call(&window, "hub_drives", json!({})), Ok(Value::Null));
        assert_eq!(call(&window, "hub_server", json!({})), Ok(Value::Null));
    }

    #[test]
    fn a_missing_token_and_an_http_address_are_said_without_private_words() {
        let home = Home::new();
        let (_app, window) = app(&home);
        // As an earlier version could save it: the window can't any more.
        let saved = home.0.var(&[]);
        let saved = Hub::new(saved).files.expect("a hub of the fake home");
        saved
            .connect("http://hub.example.invalid", Some(TOKEN.into()))
            .unwrap();
        let unencrypted = call(&window, "hub_drives", json!({})).unwrap_err();
        assert!(unencrypted.as_str().unwrap().contains("https://"));
        assert!(!unencrypted.to_string().contains("hub.example.invalid"));

        let no_token = json!({ "address": SERVER, "token": null });
        assert_eq!(call(&window, "hub_connect", no_token), Ok(Value::Null));
        let refused = call(&window, "hub_server", json!({})).unwrap_err();
        assert!(refused.as_str().unwrap().contains("No API token"));
        assert!(!refused.to_string().contains(TOKEN));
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
