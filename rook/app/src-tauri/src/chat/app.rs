//! The chat in the app: its commands for the window, and its place in Tauri.
//! The commands only pass on, off the main thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::plugin::TauriPlugin;
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

use tauri_plugin_dialog::DialogExt;

use super::folders::{Chosen, FolderPick, Projects, SessionView};
use super::search::SearchView;
use super::undo::UndoQuestion;
use super::view::{ChatError, ChatView, ErrorKind};
use super::{Chats, Desk, SAVE_EVERY};
use crate::cloud::client::GATEWAY;
use crate::cloud::key::KEYRING;
use crate::cloud::relay::Upstream;
use crate::engines::{Decision, chosen};
use crate::git::screen;
use crate::git::worktrees::Start;
use crate::policy::Mode;
use crate::prefs;
use crate::runtime::{ModelEntry, Runtime, RuntimeError};
use crate::store::{Holds, Store};
use crate::team::{Role, RoleView};

/// Every `ChatEvent` is sent to the window under this name.
pub const CHAT_EVENT: &str = "rook://chat";

/// Holds the chats, and ends them when Rook exits. Setting them up opens no
/// store: a conversation or the warm-up does, so a damaged one can't keep Rook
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
        .on_page_load(|webview, payload| page_load(webview, payload.event()))
        .on_event(|app, event| {
            if let RunEvent::Exit = event
                && let Some(chats) = app.try_state::<Arc<Chats>>()
            {
                chats.close();
            }
        })
        .build()
}

/// A page that starts to load takes the place of the one the cards were on.
fn page_load<R: tauri::Runtime>(app: &impl Manager<R>, event: PageLoadEvent) {
    if event == PageLoadEvent::Started
        && let Some(chats) = app.try_state::<Arc<Chats>>()
    {
        chats.page_lost();
    }
}

fn desk<R: tauri::Runtime>(app: &AppHandle<R>) -> Desk {
    let (for_engine, for_events) = (app.clone(), app.clone());
    let for_memory = app.clone();
    let for_git = app.clone();
    let (for_cloud, for_relay) = (app.clone(), app.clone());
    let for_cloud_engine = app.clone();
    Desk {
        cloud: Box::new(move |may_send| {
            let upstream = move || {
                let may_send = Arc::clone(&may_send);
                Upstream {
                    client: GATEWAY,
                    keyring: KEYRING,
                    var: Box::new(|name| std::env::var_os(name)),
                    may_send: Box::new(move || may_send()),
                }
            };
            let runtime = for_cloud_engine.state::<Arc<Runtime>>();
            chosen::for_cloud(&runtime, Box::new(upstream))
        }),
        close_cloud: Box::new(move |is_meant| {
            let runtime = for_relay.state::<Arc<Runtime>>();
            runtime.close_cloud_relay_where(is_meant);
        }),
        stop_cloud: Box::new(move |is_meant| {
            let runtime = for_cloud.state::<Arc<Runtime>>();
            runtime.discard_cloud_opencode_where(is_meant);
        }),
        // The Git page's, so that both wait for each other in a repository.
        git: Box::new(move || {
            let tools = for_git.state::<Arc<screen::Desk>>().tools();
            tools
                .map(|tools| Arc::clone(&tools.git))
                .map_err(|problem| problem.message)
        }),
        open_store: Box::new(Store::open_default),
        engine: Box::new(move |pinned| {
            chosen::for_chat(&for_engine.state::<Arc<Runtime>>(), pinned)
                .map_err(|error| error.to_string())
        }),
        var: Box::new(|name| std::env::var_os(name)),
        memory_on: Box::new(move || for_memory.state::<Arc<prefs::Store>>().now().memory),
        // Fails only while the window closes, when nobody looks.
        tell: Box::new(move |event| {
            crate::notices::tell(&for_events, event);
            drop(for_events.emit(CHAT_EVENT, event));
        }),
        save_every: SAVE_EVERY,
    }
}

async fn off_main<T: Send + 'static>(
    chats: State<'_, Arc<Chats>>,
    work: impl FnOnce(&Chats) -> Result<T, ChatError> + Send + 'static,
) -> Result<T, ChatError> {
    let chats = Arc::clone(&chats);
    let done = tauri::async_runtime::spawn_blocking(move || work(&chats)).await;
    done.unwrap_or_else(|_| Err(mistake()))
}

fn mistake() -> ChatError {
    ChatError::new(ErrorKind::Internal, "Rook made a mistake; try it again")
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

/// `Chats::decide`: the owner's answer to a card.
#[tauri::command]
pub async fn chat_decide(
    chats: State<'_, Arc<Chats>>,
    session: i64,
    answer: i64,
    number: u64,
    decision: Decision,
) -> Result<bool, ChatError> {
    off_main(chats, move |chats| {
        Ok(chats.decide(session, answer, number, decision))
    })
    .await
}

/// `Chats::set_mode`.
#[tauri::command]
pub async fn chat_set_mode(
    chats: State<'_, Arc<Chats>>,
    session: i64,
    mode: Mode,
) -> Result<(), ChatError> {
    off_main(chats, move |chats| chats.set_mode(session, mode)).await
}

/// `Chats::set_memory`.
#[tauri::command]
pub async fn chat_set_memory(
    chats: State<'_, Arc<Chats>>,
    session: i64,
    on: bool,
) -> Result<(), ChatError> {
    off_main(chats, move |chats| chats.set_memory(session, on)).await
}

/// `Chats::roles`.
#[tauri::command]
pub async fn team_roles(chats: State<'_, Arc<Chats>>) -> Result<Vec<RoleView>, ChatError> {
    off_main(chats, Chats::roles).await
}

/// `Chats::set_role_words`.
#[tauri::command]
pub async fn team_set_words(
    chats: State<'_, Arc<Chats>>,
    role: Role,
    words: String,
) -> Result<RoleView, ChatError> {
    off_main(chats, move |chats| chats.set_role_words(role, &words)).await
}

fn no_model(error: RuntimeError) -> ChatError {
    ChatError::new(ErrorKind::NoModel, error.to_string())
}

/// The models that can be used now, from the runtime.
#[tauri::command]
pub async fn model_list(runtime: State<'_, Arc<Runtime>>) -> Result<Vec<ModelEntry>, ChatError> {
    let runtime = Arc::clone(&runtime);
    let done = tauri::async_runtime::spawn_blocking(move || chosen::models(&runtime)).await;
    done.map_err(|_| mistake())?.map_err(no_model)
}

/// `Chats::choose_model`, after the runtime has loaded the model.
#[tauri::command]
pub async fn chat_choose_model(
    chats: State<'_, Arc<Chats>>,
    runtime: State<'_, Arc<Runtime>>,
    session: i64,
    model: String,
) -> Result<(), ChatError> {
    let runtime = Arc::clone(&runtime);
    off_main(chats, move |chats| {
        chats.check_model_change(session)?;
        chosen::load_model(&runtime, &model).map_err(no_model)?;
        chats.choose_model(session, &model)
    })
    .await
}

/// `Chats::pin_model`, after the runtime has loaded the model.
#[tauri::command]
pub async fn chat_pin_model(
    chats: State<'_, Arc<Chats>>,
    runtime: State<'_, Arc<Runtime>>,
    session: i64,
    model: Option<String>,
) -> Result<(), ChatError> {
    let runtime = Arc::clone(&runtime);
    off_main(chats, move |chats| {
        chats.check_pin(session)?;
        if let Some(model) = &model {
            chosen::load_model(&runtime, model).map_err(no_model)?;
        }
        chats.pin_model(session, model.as_deref())
    })
    .await
}

/// `Chats::sessions`.
#[tauri::command]
pub async fn session_list(chats: State<'_, Arc<Chats>>) -> Result<Vec<SessionView>, ChatError> {
    off_main(chats, Chats::sessions).await
}

/// `Chats::projects`.
#[tauri::command]
pub async fn project_list(chats: State<'_, Arc<Chats>>) -> Result<Projects, ChatError> {
    off_main(chats, Chats::projects).await
}

/// Whether the system's folder chooser is open. One at a time: each one keeps
/// a thread waiting, and the window could ask for many.
static CHOOSING: AtomicBool = AtomicBool::new(false);

/// Says that the chooser is closed again, however `project_choose` ends.
struct Chooser;

impl Chooser {
    /// None while another one is open.
    fn open() -> Option<Chooser> {
        // Made only for the one that opens it: one made and dropped for a
        // refused call would say that the open one has closed.
        if CHOOSING.swap(true, Ordering::SeqCst) {
            return None;
        }
        Some(Chooser)
    }
}

impl Drop for Chooser {
    fn drop(&mut self) {
        CHOOSING.store(false, Ordering::SeqCst);
    }
}

/// Opens the system's folder chooser and makes what the owner picks a project
/// (`Chats::add_project`). Nothing, if the owner closed it. The path comes from
/// the chooser and never from the window, which is why this takes none.
#[tauri::command]
pub async fn project_choose<R: tauri::Runtime>(
    app: AppHandle<R>,
    chats: State<'_, Arc<Chats>>,
) -> Result<Option<Chosen>, ChatError> {
    let Some(chooser) = Chooser::open() else {
        let message = "the folder chooser is open already";
        return Err(ChatError::new(ErrorKind::Busy, message));
    };
    let (told, picked) = std::sync::mpsc::channel();
    app.dialog()
        .file()
        .set_title("Choose a project folder")
        .pick_folder(move |folder| drop(told.send(folder)));
    off_main(chats, move |chats| {
        // Held until the owner has answered, or the chooser failed.
        let _chooser = chooser;
        // Nothing at all is sent if the chooser could not be opened.
        let Ok(folder) = picked.recv() else {
            let message = "the system's folder chooser could not be opened";
            return Err(ChatError::new(ErrorKind::Internal, message));
        };
        let Some(folder) = folder else {
            return Ok(None);
        };
        let path = folder.into_path().map_err(|_| mistake())?;
        chats.add_project(&path).map(Some)
    })
    .await
}

/// `Chats::forget_project`: the owner's yes, with the chats it named.
#[tauri::command]
pub async fn project_forget(
    chats: State<'_, Arc<Chats>>,
    project: i64,
    bound: Vec<i64>,
) -> Result<(), ChatError> {
    off_main(chats, move |chats| chats.forget_project(project, &bound)).await
}

/// `Chats::worktree_start`.
#[tauri::command]
pub async fn worktree_start(
    chats: State<'_, Arc<Chats>>,
    project: String,
) -> Result<Start, ChatError> {
    off_main(chats, move |chats| chats.worktree_start(&project)).await
}

/// `Chats::create`.
#[tauri::command]
pub async fn session_new(
    chats: State<'_, Arc<Chats>>,
    folder: FolderPick,
    drafts: Vec<i64>,
) -> Result<i64, ChatError> {
    off_main(chats, move |chats| chats.create(&folder, &drafts)).await
}

/// `Chats::relink`.
#[tauri::command]
pub async fn session_relink(
    chats: State<'_, Arc<Chats>>,
    session: i64,
    from: String,
    folder: FolderPick,
) -> Result<(), ChatError> {
    off_main(chats, move |chats| chats.relink(session, &from, &folder)).await
}

/// `Chats::search`.
#[tauri::command]
pub async fn session_search(
    chats: State<'_, Arc<Chats>>,
    text: String,
) -> Result<SearchView, ChatError> {
    off_main(chats, move |chats| chats.search(&text)).await
}

/// `Chats::rename`.
#[tauri::command]
pub async fn session_rename(
    chats: State<'_, Arc<Chats>>,
    session: i64,
    name: String,
) -> Result<(), ChatError> {
    off_main(chats, move |chats| chats.rename(session, &name)).await
}

/// `Chats::kept_files`.
#[tauri::command]
pub async fn session_kept_files(
    chats: State<'_, Arc<Chats>>,
    session: i64,
) -> Result<Vec<String>, ChatError> {
    off_main(chats, move |chats| chats.kept_files(session)).await
}

/// `Chats::holds`.
#[tauri::command]
pub async fn session_holds(chats: State<'_, Arc<Chats>>, session: i64) -> Result<Holds, ChatError> {
    off_main(chats, move |chats| chats.holds(session)).await
}

/// `Chats::delete`.
#[tauri::command]
pub async fn session_delete(
    chats: State<'_, Arc<Chats>>,
    session: i64,
    messages: u32,
) -> Result<Option<String>, ChatError> {
    off_main(chats, move |chats| chats.delete(session, messages)).await
}

/// `Chats::undo_ask`.
#[tauri::command]
pub async fn chat_undo_ask(
    chats: State<'_, Arc<Chats>>,
    session: i64,
    change: i64,
) -> Result<UndoQuestion, ChatError> {
    off_main(chats, move |chats| chats.undo_ask(session, change)).await
}

/// `Chats::undo`: the owner's yes to that question.
#[tauri::command]
pub async fn chat_undo(
    chats: State<'_, Arc<Chats>>,
    session: i64,
    change: i64,
    token: String,
) -> Result<(), ChatError> {
    off_main(chats, move |chats| chats.undo(session, change, &token)).await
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

    /// `chat_decide`, with the window's names for a card and its answer. A page
    /// that loads again ends the answer whose card is open.
    #[test]
    fn the_window_can_answer_a_card_and_a_new_page_cannot() {
        let room = Room::new("decidecommand");
        room.may_make("note.txt");
        let id = room.session();
        room.stage.plays([Does::Write(1), Does::Done(None)]);
        room.stage.plays([Does::Write(1), Does::Done(None)]);
        let desk = room.desk();
        let app = mock_builder()
            .plugin(plugin_with(move |_| desk))
            .invoke_handler(tauri::generate_handler![
                crate::chat::app::chat_open,
                crate::chat::app::chat_send,
                crate::chat::app::chat_decide,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = main_window(&app);
        let card = |answer: &Value| {
            for _ in 0..1000 {
                let view = call(&window, "chat_open", json!({ "session": id })).unwrap();
                if !view["card"].is_null() {
                    let number = &view["card"]["number"];
                    return json!({ "session": id, "answer": answer, "number": number });
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("no card was shown");
        };
        let decide = |card: &Value, decision: &str| {
            let mut arguments = card.clone();
            arguments["decision"] = decision.into();
            call(&window, "chat_decide", arguments)
        };
        let send = json!({ "session": id, "text": "write it" });

        let first = card(&call(&window, "chat_send", send.clone()).unwrap());
        let error = decide(&first, "always").unwrap_err();
        assert!(error.to_string().contains("invalid args"), "{error}");
        // The window's yes reaches the card, which shows a new file, and a
        // card takes one answer.
        assert_eq!(decide(&first, "approve"), Ok(json!(true)));
        assert_eq!(decide(&first, "deny"), Ok(json!(false)));

        let view = || call(&window, "chat_open", json!({ "session": id })).unwrap();
        while view()["messages"][1]["state"] == "running" {
            std::thread::sleep(Duration::from_millis(10));
        }
        let second = card(&call(&window, "chat_send", send).unwrap());
        page_load(app.handle(), PageLoadEvent::Finished);
        assert!(
            !view()["card"].is_null(),
            "only the start of a load ends it"
        );
        page_load(app.handle(), PageLoadEvent::Started);
        assert!(view()["card"].is_null());
        assert_eq!(decide(&second, "deny"), Ok(json!(false)));
    }

    /// `chat_set_mode`, with the window's names for a chat's two modes. No other
    /// word is one.
    #[test]
    fn the_window_can_set_a_chats_mode() {
        let room = Room::new("modecommand");
        let id = room.session();
        let desk = room.desk();
        let app = mock_builder()
            .plugin(plugin_with(move |_| desk))
            .invoke_handler(tauri::generate_handler![
                crate::chat::app::chat_open,
                crate::chat::app::chat_set_mode,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = main_window(&app);
        let mode = || {
            let view = call(&window, "chat_open", json!({ "session": id })).unwrap();
            view["mode"].clone()
        };
        let set = |mode: &str| {
            let arguments = json!({ "session": id, "mode": mode });
            call(&window, "chat_set_mode", arguments)
        };
        assert_eq!(mode(), "ask_always");
        let error = set("read_anywhere").unwrap_err();
        assert!(error.to_string().contains("invalid args"), "{error}");
        assert_eq!(mode(), "ask_always");
        for wanted in ["read_in_folder", "ask_always"] {
            assert_eq!(set(wanted), Ok(Value::Null));
            assert_eq!(mode(), wanted);
        }
    }

    /// No other test opens a chooser, so the flag is this test's alone.
    #[test]
    fn only_one_folder_chooser_is_open_at_a_time() {
        let first = Chooser::open();
        assert!(first.is_some());
        assert!(Chooser::open().is_none());
        // A refused one must not mark the open one as closed.
        assert!(Chooser::open().is_none());
        drop(first);
        let again = Chooser::open();
        assert!(again.is_some());
        drop(again);
        assert!(Chooser::open().is_some());
    }

    /// The commands for sessions and their folders, with the window's names for
    /// everything, as docs/rook-chat.md has them.
    #[test]
    fn the_window_can_list_start_relink_and_delete_sessions() {
        let room = Room::new("sessioncommands");
        let gone = room.home().join("Documents/Projects/gone");
        let moved = room.session_in(gone.clone());
        let desk = room.desk();
        let app = mock_builder()
            .plugin(plugin_with(move |_| desk))
            .invoke_handler(tauri::generate_handler![
                crate::chat::app::session_list,
                crate::chat::app::project_list,
                crate::chat::app::project_forget,
                crate::chat::app::session_new,
                crate::chat::app::session_relink,
                crate::chat::app::session_delete,
                crate::chat::app::session_holds,
                crate::chat::app::session_search,
                crate::chat::app::session_rename,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = main_window(&app);
        let projects = room.home().join("Documents/Projects");
        assert_eq!(
            call(&window, "project_list", json!({})),
            Ok(json!({
                "path": projects, "real": projects, "names": ["app"], "left_out": 0, "picked": [],
            }))
        );
        // A path is no choice, neither instead of a number nor as a name.
        for folder in [
            json!({ "kind": "picked", "path": projects.join("app") }),
            json!({ "kind": "project", "name": projects.join("app") }),
        ] {
            let relink = json!({ "session": moved, "from": gone, "folder": folder });
            assert!(call(&window, "session_relink", relink).is_err(), "{folder}");
        }
        let folder = json!({ "kind": "project", "name": "app" });
        let relink = json!({ "session": moved, "from": gone, "folder": folder });
        assert_eq!(call(&window, "session_relink", relink), Ok(Value::Null));
        // A new one is listed first, also in the same millisecond.
        let home = json!({ "folder": { "kind": "home" }, "drafts": [moved] });
        let new = call(&window, "session_new", home).unwrap();
        let view = |id: &Value, kind: &str, path: std::path::PathBuf| {
            json!({
                "session": id, "title": "", "doing": "nothing",
                "folder": { "kind": kind, "path": path, "missing": false },
            })
        };
        // The list without the times, which are the clock's.
        let listed = || {
            let mut list = call(&window, "session_list", json!({})).unwrap();
            for one in list.as_array_mut().unwrap() {
                let used = one.as_object_mut().unwrap().remove("used_ms");
                assert!(used.is_some_and(|ms| ms.as_i64() > Some(0)));
            }
            list
        };
        assert_eq!(
            listed(),
            json!([
                view(&new, "home", room.home()),
                view(&json!(moved), "project", projects.join("app")),
            ])
        );
        let rename = json!({ "session": moved, "name": "Forest" });
        assert_eq!(call(&window, "session_rename", rename), Ok(Value::Null));
        let search = json!({ "text": "forest" });
        let folder = view(&json!(moved), "project", projects.join("app"))["folder"].clone();
        assert_eq!(
            call(&window, "session_search", search),
            Ok(json!({ "more": false, "found": [{
                "session": moved, "title": "Forest", "folder": folder,
                "before": "", "found": "Forest", "after": "",
            }] }))
        );
        // Without a folder there is no session, least of all in Home.
        let error = call(&window, "session_new", json!({ "drafts": [] })).unwrap_err();
        assert!(error.to_string().contains("invalid args"), "{error}");
        let held = call(&window, "session_holds", json!({ "session": moved }));
        assert_eq!(
            held,
            Ok(json!({ "messages": 0, "notes": 0, "old_versions": 0 }))
        );
        let stale = json!({ "session": moved, "messages": 1 });
        let refused = call(&window, "session_delete", stale).unwrap_err();
        assert_eq!(refused["kind"], "changed");
        // A second time it is gone already, which is no error.
        for _ in 0..2 {
            let delete = json!({ "session": moved, "messages": 0 });
            assert_eq!(call(&window, "session_delete", delete), Ok(Value::Null));
        }
        assert_eq!(listed(), json!([view(&new, "home", room.home())]));
        // A chosen folder is forgotten by its number and the chats the owner saw.
        let site = room.home().join("site");
        std::fs::create_dir(&site).unwrap();
        let chats = app.state::<Arc<Chats>>();
        let crate::chat::folders::Chosen::Picked { project, .. } =
            chats.add_project(&site).unwrap()
        else {
            panic!("it is a folder outside the projects folder");
        };
        let forget = json!({ "project": project, "bound": [] });
        assert_eq!(call(&window, "project_forget", forget), Ok(Value::Null));
        assert_eq!(chats.projects().unwrap().picked, []);
        std::fs::remove_dir(&site).unwrap();
    }

    /// `worktree_start`, with the window's names. Its pick for `session_new` is
    /// read in `chat/tests/worktrees.rs`.
    #[test]
    fn the_window_can_ask_what_a_worktree_would_start_from() {
        let room = Room::new("worktreecommand");
        let desk = room.desk();
        let app = mock_builder()
            .plugin(plugin_with(move |_| desk))
            .invoke_handler(tauri::generate_handler![crate::chat::app::worktree_start])
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = main_window(&app);
        let asked = call(&window, "worktree_start", json!({ "project": "app" }));
        let error = asked.unwrap_err().to_string();
        assert!(error.contains("not a Git repository"), "{error}");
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
