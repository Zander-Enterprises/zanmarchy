// What build.rs shares with src/acl_tests.rs, chiefly the commands src/lib.rs
// registers: the one list behind the app ACL manifest and the capability.

/// The command names inside `generate_handler![...]` in lib.rs's source.
/// Panics on anything it can't read, so no command is left out unnoticed.
/// A command renamed with `#[tauri::command(rename = ...)]` is not supported:
/// this reads the function's name, not the new one.
pub fn registered_commands(source: &str) -> Vec<String> {
    // Without the comments, which may hold commas and brackets.
    let code: String = source
        .lines()
        .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
        .collect::<Vec<_>>()
        .join("\n");
    let (_, after) = code
        .split_once("invoke_handler(tauri::generate_handler![")
        .expect("src/lib.rs registers no commands");
    let (list, _) = after
        .split_once("])")
        .expect("generate_handler! is not closed");
    list.split(',')
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(command_name)
        .collect()
}

/// `path` as a glob pattern that matches only itself. tauri-build globs the
/// permissions' path, which holds the checkout folder's name.
pub fn literal_pattern(path: &str) -> String {
    path.chars()
        .map(|c| match c {
            '[' | ']' | '*' | '?' => format!("[{c}]"),
            _ => c.to_string(),
        })
        .collect()
}

/// The name of the permission that allows `command`.
pub fn permission_name(command: &str) -> String {
    format!("allow-{}", command.replace('_', "-"))
}

/// The last part of a command's path, which is the name the page calls.
fn command_name(path: &str) -> String {
    let is_path = path
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':');
    assert!(is_path, "can't read `{path}` in generate_handler!");
    path.rsplit("::").next().unwrap_or(path).to_string()
}
