// Parallel branches add lines here: one module and one command per line, new
// ones at the end.
pub mod git;
mod group_signal;
pub mod runtime;
pub mod store;
#[cfg(test)]
mod test_wall;
mod version;

use tauri::{Builder, Runtime};

/// Everything Rook adds to Tauri. The tests run this same registration on
/// Tauri's mock runtime, so they need no window.
fn register<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder
        .plugin(runtime::plugin(runtime::Config::from_env()))
        .invoke_handler(tauri::generate_handler![
            version::app_version,
            runtime::runtime_status,
            //
        ])
}

pub fn run() {
    register(tauri::Builder::default())
        .run(tauri::generate_context!())
        .expect("Rook could not start");
}

#[cfg(test)]
mod tests {
    use tauri::{
        WebviewWindowBuilder,
        ipc::{CallbackFn, InvokeBody},
        test::{INVOKE_KEY, get_ipc_response, mock_builder, mock_context, noop_assets},
        webview::InvokeRequest,
    };

    #[test]
    fn the_frontend_can_ask_for_the_version() {
        let app = super::register(mock_builder())
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let answer = get_ipc_response(
            &window,
            InvokeRequest {
                cmd: "app_version".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: "tauri://localhost".parse().unwrap(),
                body: InvokeBody::default(),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .unwrap()
        .deserialize::<serde_json::Value>()
        .unwrap();
        assert_eq!(answer, env!("CARGO_PKG_VERSION"));
    }
}
