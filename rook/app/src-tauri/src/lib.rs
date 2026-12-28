// Parallel branches add lines here: one module and one command per line, new
// ones at the end.
#[cfg(test)]
mod acl_tests;
mod ask;
pub mod change;
pub mod chat;
pub mod cli;
pub mod cloud;
pub mod confirm;
mod doctor;
mod drive;
pub mod editor;
pub mod engines;
pub mod git;
mod group_signal;
pub mod hub;
pub mod instance;
pub mod memory;
pub mod notices;
pub mod policy;
mod port;
pub mod prefs;
mod random;
mod replacer;
pub mod runtime;
pub mod sandbox;
mod security;
mod storage;
pub mod store;
pub mod team;
#[cfg(test)]
mod test_program;
#[cfg(test)]
mod test_wall;
pub mod text_size;
mod version;
pub mod writer;
mod zanmarchy;

use std::ffi::OsString;
use std::process::ExitCode;
use std::sync::Arc;

use tauri::{Builder, Manager, Runtime};

/// Everything Rook adds to Tauri. The tests run this same registration on
/// Tauri's mock runtime, so they need no window.
fn register<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder
        // Before the runtime, so that at the exit an answer is saved as stopped
        // before its engine is gone.
        .plugin(chat::app::plugin())
        .plugin(runtime::plugin(runtime::Config::from_env()))
        .plugin(ask::plugin())
        .plugin(git::screen::plugin())
        .plugin(git::changes::plugin())
        .plugin(git::exchange::plugin())
        .plugin(git::history::plugin())
        .plugin(git::merging::plugin())
        .plugin(git::clone::commands::plugin())
        .plugin(git::forge::commands::plugin())
        .plugin(hub::commands::plugin())
        .plugin(editor::app::plugin())
        .plugin(prefs::plugin())
        .plugin(notices::plugin())
        .plugin(team::app::plugin())
        .plugin(runtime::machines::app::plugin())
        .plugin(text_size::plugin())
        .plugin(memory::app::plugin())
        .plugin(security::plugin())
        // The system's folder chooser, for `project_choose`. The window gets no
        // permission of the plugin's own.
        .plugin(tauri_plugin_dialog::init())
        // Each command also needs allow-<name> in capabilities/default.json.
        .invoke_handler(tauri::generate_handler![
            version::app_version,
            runtime::runtime_status,
            ask::take_asks,
            chat::app::chat_open,
            chat::app::chat_send,
            chat::app::chat_retry,
            chat::app::chat_stop,
            chat::app::chat_decide,
            chat::app::chat_set_mode,
            chat::app::chat_set_memory,
            chat::app::model_list,
            chat::app::chat_choose_model,
            chat::app::chat_pin_model,
            chat::app::session_list,
            chat::app::project_list,
            chat::app::project_choose,
            chat::app::project_forget,
            chat::app::session_new,
            chat::app::worktree_start,
            chat::app::session_relink,
            chat::app::session_delete,
            chat::app::session_holds,
            chat::app::session_search,
            chat::app::session_rename,
            chat::app::session_kept_files,
            chat::app::chat_undo_ask,
            chat::app::chat_undo,
            git::screen::git_look,
            git::screen::git_ask_forgejo,
            git::screen::git_remember,
            git::screen::git_confirm_github_only,
            git::chats::git_chat_repository,
            git::chats::git_repository_chat,
            git::chats::git_model_works,
            git::exchange::git_sync_look,
            git::exchange::git_sync_fetch,
            git::exchange::git_sync_pull,
            git::exchange::git_sync_ask_pull,
            git::exchange::git_sync_push,
            git::exchange::git_sync_ask_force,
            git::exchange::git_sync_force_push,
            git::exchange::git_sync_stop,
            git::exchange::git_branches,
            git::exchange::git_branch_switch,
            git::exchange::git_branch_create,
            git::exchange::git_branch_ask_delete,
            git::exchange::git_branch_delete,
            git::exchange::git_worktree_ask_remove,
            git::exchange::git_worktree_remove,
            git::exchange::git_branch_stop,
            git::changes::git_changes_open,
            git::changes::git_changes_close,
            git::changes::git_changes_refresh,
            git::changes::git_changes_look,
            git::changes::git_changes_file,
            git::changes::git_changes_leftovers,
            git::changes::git_changes_stage,
            git::changes::git_changes_stage_all,
            git::changes::git_changes_unstage_all,
            git::changes::git_changes_discard_ask,
            git::changes::git_changes_discard,
            git::changes::git_stash_list,
            git::changes::git_stash_contents,
            git::changes::git_stash_file,
            git::changes::git_stash_put_aside,
            git::changes::git_stash_restore,
            git::changes::git_stash_ask_delete,
            git::changes::git_stash_delete,
            git::changes::git_commit,
            git::changes::git_commit_stop,
            git::changes::git_amend_ask,
            git::changes::git_amend,
            git::changes::git_undo_ask,
            git::changes::git_undo,
            git::closing::git_is_pushing,
            git::closing::git_close_rook,
            git::history::git_history_look,
            git::history::git_history_page,
            git::history::git_history_commit,
            git::history::git_history_diff,
            git::merging::git_merge_state,
            git::merging::git_merge_look,
            git::merging::git_merge_ask,
            git::merging::git_merge_start,
            git::merging::git_merge_ask_keep,
            git::merging::git_merge_keep,
            git::merging::git_merge_open,
            git::merging::git_merge_settle,
            git::merging::git_merge_ask_abort,
            git::merging::git_merge_abort,
            git::merging::git_merge_ask_finish,
            git::merging::git_merge_finish,
            git::clone::commands::git_clone_list,
            git::clone::commands::git_clone_choose,
            git::clone::commands::git_clone_start,
            git::clone::commands::git_clone_stop,
            git::forge::commands::git_pull_open,
            git::forge::commands::git_pull_merge_ask,
            git::forge::commands::git_pull_merge,
            git::forge::commands::git_pull_sending,
            git::forge::view::git_pull_list,
            git::forge::view::git_pull_show,
            git::forge::view::git_pull_checks,
            git::forge::browser::git_pull_browse,
            hub::commands::hub_status,
            hub::commands::hub_connect,
            hub::commands::hub_ask_disconnect,
            hub::commands::hub_disconnect,
            hub::commands::hub_apps,
            hub::commands::hub_app_add,
            hub::commands::hub_app_edit,
            hub::commands::hub_app_remove,
            hub::commands::hub_server,
            hub::commands::hub_drives,
            hub::commands::backup::hub_ask_backup,
            hub::commands::backup::hub_back_up,
            editor::app::editor_list,
            editor::app::editor_open,
            editor::app::editor_save,
            editor::app::editor_unsaved,
            zanmarchy::zanmarchy_models,
            zanmarchy::zanmarchy_apps,
            editor::app::editor_files,
            editor::app::editor_compare,
            editor::look::editor_look,
            editor::look::editor_look_set,
            editor::app::editor_marks,
            chat::app::team_roles,
            chat::app::team_set_words,
            team::app::job_look,
            team::app::job_start,
            team::app::job_pause,
            team::app::job_stop,
            runtime::machines::app::machines_look,
            runtime::machines::app::machine_choose,
            runtime::machines::app::machine_ask,
            notices::notices_on,
            notices::notices_set,
            text_size::text_size,
            text_size::text_size_change,
            doctor::doctor_check,
            memory::app::memory_list,
            memory::app::memory_add,
            memory::app::memory_edit,
            memory::app::memory_delete,
            memory::app::memory_set_cloud,
            memory::app::memory_reach,
            memory::app::memory_set_on,
            storage::disk_usage,
            security::security_report,
            //
        ])
}

/// Runs `rook` with the arguments after its name. A second call hands its
/// request to the running Rook and ends; the first opens the window and runs
/// until it is closed.
pub fn run(args: impl IntoIterator<Item = OsString>) -> ExitCode {
    let first = match cli::begin(args, instance::channel_dir()) {
        Ok(first) => first,
        Err(code) => return ExitCode::from(code),
    };
    let app = ask::serve(register(tauri::Builder::default()), first)
        .build(tauri::generate_context!())
        .expect("Rook could not start");
    // The chats hold the store, so they are asked for the owner's model choice.
    let chats = Arc::clone(&app.state::<Arc<chat::Chats>>());
    engines::chosen::start_models(&app.state::<Arc<runtime::Runtime>>(), move || {
        chats.chosen_model()
    });
    app.run(|_, _| {});
    ExitCode::from(cli::EXIT_OK)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::sync::{Arc, Mutex};

    use serde_json::{Value, json};
    use tauri::{
        App, RunEvent, WebviewWindow, WebviewWindowBuilder,
        ipc::{CallbackFn, InvokeBody},
        test::{
            INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
        },
        webview::InvokeRequest,
    };

    use crate::instance::tests::Scratch;
    use crate::{ask, cli};

    pub(crate) fn main_window(app: &App<MockRuntime>) -> WebviewWindow<MockRuntime> {
        WebviewWindowBuilder::new(app, "main", Default::default())
            .build()
            .unwrap()
    }

    /// The address of Rook's own page.
    pub(crate) const PAGE: &str = "tauri://localhost";

    /// Calls `command` as the frontend does.
    pub(crate) fn call(
        window: &WebviewWindow<MockRuntime>,
        command: &str,
        arguments: Value,
    ) -> Result<Value, Value> {
        call_from(window, PAGE, command, arguments)
    }

    /// Calls `command` as a page at `url` does.
    pub(crate) fn call_from(
        window: &WebviewWindow<MockRuntime>,
        url: &str,
        command: &str,
        arguments: Value,
    ) -> Result<Value, Value> {
        let request = InvokeRequest {
            cmd: command.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: url.parse().unwrap(),
            body: InvokeBody::Json(arguments),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        };
        get_ipc_response(window, request).map(|answer| answer.deserialize().unwrap())
    }

    #[test]
    fn the_frontend_can_ask_for_the_version() {
        let app = super::register(mock_builder())
            .build(mock_context(noop_assets()))
            .unwrap();
        let answer = call(&main_window(&app), "app_version", json!({}));
        assert_eq!(answer, Ok(json!(env!("CARGO_PKG_VERSION"))));
    }

    // Each call but the last has an argument that doesn't fit, so none of them
    // opens the owner's conversations.
    #[test]
    fn the_window_can_call_the_chat() {
        let app = super::register(mock_builder())
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = main_window(&app);
        // Not session_list and project_list: they take none, and would read the
        // owner's own.
        for command in [
            "chat_open",
            "chat_send",
            "chat_retry",
            "chat_decide",
            "chat_set_mode",
            "chat_set_memory",
            "chat_choose_model",
            "chat_pin_model",
            "session_new",
            "worktree_start",
            "session_relink",
            "session_delete",
            "session_holds",
            "session_kept_files",
            "chat_undo_ask",
            "chat_undo",
            "team_set_words",
        ] {
            let error = call(&window, command, json!({ "session": "x" })).unwrap_err();
            assert!(error.to_string().contains("invalid args"), "{error}");
        }
        let nothing = call(&window, "chat_stop", json!({ "session": 1, "answer": 1 }));
        assert_eq!(nothing, Ok(json!(false)));
    }

    // Each call has an argument that doesn't fit, so none opens the owner's notes.
    #[test]
    fn the_window_can_call_memory() {
        let app = super::register(mock_builder())
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = main_window(&app);
        // Not memory_list or memory_reach: neither has an argument that must be there.
        for command in [
            "memory_add",
            "memory_edit",
            "memory_delete",
            "memory_set_cloud",
            "memory_set_on",
        ] {
            let error = call(&window, command, json!({ "id": "x" })).unwrap_err();
            assert!(error.to_string().contains("invalid args"), "{error}");
        }
    }

    // Not git_look and git_ask_forgejo: they would run the owner's own `git`
    // and `forgejo-api`.
    #[test]
    fn the_window_can_call_the_git_screen() {
        let app = super::register(mock_builder())
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = main_window(&app);
        for command in [
            "git_remember",
            "git_confirm_github_only",
            "git_chat_repository",
            "git_repository_chat",
            "git_model_works",
            "git_sync_look",
            "git_sync_fetch",
            "git_sync_pull",
            "git_sync_ask_pull",
            "git_sync_push",
            "git_sync_ask_force",
            "git_sync_force_push",
            "git_sync_stop",
            "git_branches",
            "git_branch_switch",
            "git_branch_create",
            "git_branch_ask_delete",
            "git_branch_delete",
            "git_worktree_ask_remove",
            "git_worktree_remove",
            "git_branch_stop",
            "git_changes_open",
            "git_changes_close",
            "git_changes_refresh",
            "git_changes_look",
            "git_changes_file",
            "git_changes_leftovers",
            "git_changes_stage",
            "git_changes_stage_all",
            "git_changes_unstage_all",
            "git_changes_discard_ask",
            "git_changes_discard",
            "git_stash_list",
            "git_stash_contents",
            "git_stash_file",
            "git_stash_put_aside",
            "git_stash_restore",
            "git_stash_ask_delete",
            "git_stash_delete",
            "git_commit",
            "git_amend_ask",
            "git_amend",
            "git_undo_ask",
            "git_undo",
            "git_history_look",
            "git_history_page",
            "git_history_commit",
            "git_history_diff",
            "git_merge_state",
            "git_merge_look",
            "git_merge_ask",
            "git_merge_start",
            "git_merge_ask_keep",
            "git_merge_keep",
            "git_merge_open",
            "git_merge_settle",
            "git_merge_ask_abort",
            "git_merge_abort",
            "git_merge_ask_finish",
            "git_merge_finish",
            "git_clone_list",
            "git_clone_choose",
            "git_clone_start",
            "git_pull_open",
            "git_pull_merge_ask",
            "git_pull_merge",
            "git_pull_list",
            "git_pull_show",
            "git_pull_checks",
            // It takes a `url`, which this leaves out, so no browser starts.
            "git_pull_browse",
        ] {
            let error = call(&window, command, json!({ "repository": 1 })).unwrap_err();
            assert!(error.to_string().contains("invalid args"), "{error}");
        }
        let sending = call(&window, "git_pull_sending", json!({}));
        assert_eq!(sending, Ok(json!(null)));
        let nothing = call(&window, "git_commit_stop", json!({ "repository": "x" }));
        assert_eq!(nothing, Ok(json!(false)));
        let is_pushing = call(&window, "git_is_pushing", json!({}));
        assert_eq!(is_pushing, Ok(json!(false)));
        let stopped = call(&window, "git_clone_stop", json!({ "attempt": 1 }));
        assert_eq!(stopped, Ok(json!(null)));
        assert_eq!(call(&window, "git_close_rook", json!({})), Ok(json!(null)));
    }

    // mock_context leaves permissions out, so this builds with Rook's own
    // context. Without them no `--ask` text would reach the message box.
    #[test]
    fn the_window_may_listen_for_ask_events() {
        let app = super::register(mock_builder())
            .build(tauri::generate_context!(test = true))
            .unwrap();
        let window = main_window(&app);
        let listen = json!({ "event": ask::ASK_EVENT, "target": { "kind": "Any" }, "handler": 7 });
        let id = call(&window, "plugin:event|listen", listen).unwrap();
        let unlisten = json!({ "event": ask::ASK_EVENT, "eventId": id });
        call(&window, "plugin:event|unlisten", unlisten).unwrap();
    }

    #[test]
    fn ask_with_no_rook_running_starts_one_that_has_the_text() {
        const FIRST: &str = "it's \"first\"\nzwei: grüße 🙂";
        const SECOND: &str = "--second";
        let scratch = Scratch::new();
        let dir = scratch.root.clone();
        let args = |text: &str| ["--ask", text].map(OsString::from);

        let first = cli::begin(args(FIRST), Some(dir.clone()))
            .unwrap_or_else(|code| panic!("did not become the running Rook: exit {code}"));
        let app = ask::serve(super::register(mock_builder()), first)
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = main_window(&app);
        let seen = Arc::new(Mutex::new(None));
        let result = Arc::clone(&seen);
        app.run_return(move |_, event| {
            if let RunEvent::Ready = event {
                let at_start = call(&window, "take_asks", json!({}));
                let second_exit = cli::begin(args(SECOND), Some(dir.clone())).err();
                let later = call(&window, "take_asks", json!({}));
                *result.lock().unwrap() = Some((at_start, second_exit, later));
                // The last window closing ends the app.
                window.destroy().unwrap();
            }
        });
        let expected = (Ok(json!([FIRST])), Some(cli::EXIT_OK), Ok(json!([SECOND])));
        assert_eq!(*seen.lock().unwrap(), Some(expected));
    }
}
