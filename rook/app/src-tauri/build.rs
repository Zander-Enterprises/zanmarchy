// Builds Tauri's context with an app ACL manifest, so each of Rook's commands
// runs only in a webview that a capability allows it in.

mod command_list;

use std::path::PathBuf;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=src/lib.rs");
    // Leaked because tauri-build takes a `&'static str`.
    let pattern = write_permissions().leak();
    let manifest = tauri_build::AppManifest::new().permissions_path_pattern(pattern);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("could not build Rook's Tauri context");
}

/// Writes one permission for each command lib.rs registers, and returns a glob
/// pattern for the file. In OUT_DIR, so the source tree stays untouched.
fn write_permissions() -> String {
    let source = fs::read_to_string("src/lib.rs").expect("could not read src/lib.rs");
    let permissions: String = command_list::registered_commands(&source)
        .iter()
        .map(|command| {
            let name = command_list::permission_name(command);
            format!("[[permission]]\nidentifier = \"{name}\"\ncommands.allow = [\"{command}\"]\n")
        })
        .collect();
    let out_dir = env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR");
    let file = PathBuf::from(out_dir).join("command-permissions.toml");
    fs::write(&file, permissions).expect("could not write the command permissions");
    let path = file.to_str().expect("OUT_DIR is not UTF-8");
    command_list::literal_pattern(path)
}
