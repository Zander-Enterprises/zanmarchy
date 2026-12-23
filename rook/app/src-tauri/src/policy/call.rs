//! Reads an engine's tool call into the paths it names. A tool or a field that
//! its adapter didn't list is refused, since it could name a path Rook doesn't
//! see, and so is every command.

use serde::Serialize;
use serde_json::Value;

use super::Refusal;
use super::paths;

/// The most paths one call may name in a list.
const PATHS_LIMIT: usize = 64;

/// What a tool does with the paths it is given. A card shows it by these names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Reads the named files, or lists the named folders.
    Read,
    /// Makes, changes or removes the named files.
    Write,
    /// Reads whatever it finds below the named folders.
    Search,
    /// Runs a command, so it is refused whatever its fields hold.
    Shell,
}

/// What one field of a tool's input holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// One path. Rook reads a relative one from the session's folder, so the
    /// engine must too.
    Path,
    /// A list of paths.
    Paths,
    /// A file-name pattern, matched below the search's folder.
    Pattern,
    /// Names no file and is only shown to the owner. Never use it for a field
    /// that can hold a path, such as the text of a patch.
    Shown,
}

/// One tool as its engine describes it.
#[derive(Clone, Copy, Debug)]
pub struct Tool {
    pub name: &'static str,
    pub action: Action,
    pub fields: &'static [(&'static str, Field)],
}

/// A tool call whose every field Rook knows.
#[derive(Clone, Debug)]
pub struct Call {
    pub tool: String,
    pub action: Action,
    /// The input as the engine sent it, for the card.
    pub input: Value,
    paths: Vec<String>,
}

impl Call {
    /// The only way to make a call. Every command is refused until #34's
    /// sandbox holds the engines: a command can open files it never names, and
    /// OpenCode's commands inherit its server password, so an allowed one could
    /// answer later cards itself.
    pub fn read(tools: &[Tool], name: &str, input: Value) -> Result<Call, Refusal> {
        let tool = tools
            .iter()
            .find(|tool| tool.name == name)
            .ok_or_else(|| Refusal::new(format!("Rook doesn't know the tool {name:?}")))?;
        if tool.action == Action::Shell {
            return Err(Refusal::new(
                "engines may not run commands until Rook can sandbox them".into(),
            ));
        }
        let mut call = Call {
            tool: name.to_string(),
            action: tool.action,
            input: Value::Null,
            paths: Vec::new(),
        };
        let fields = input
            .as_object()
            .ok_or_else(|| Refusal::new(format!("{name}'s input is not a set of fields")))?;
        for (key, value) in fields {
            let (_, field) = tool
                .fields
                .iter()
                .find(|(known, _)| known == key)
                .ok_or_else(|| {
                    Refusal::new(format!("Rook doesn't know the field {key:?} of {name}"))
                })?;
            call.take(*field, key, value)?;
        }
        if call.action == Action::Search && call.paths.is_empty() {
            call.paths.push(".".into());
        }
        if call.paths.is_empty() {
            return Err(Refusal::new(format!("{name} names no file")));
        }
        call.input = input;
        Ok(call)
    }

    /// The paths it names, as the engine wrote them.
    pub fn paths(&self) -> &[String] {
        &self.paths
    }

    fn take(&mut self, field: Field, key: &str, value: &Value) -> Result<(), Refusal> {
        let odd = || Refusal::new(format!("{key:?} doesn't hold what Rook expects"));
        let text = || value.as_str().map(str::to_string).ok_or_else(odd);
        match field {
            Field::Shown => {}
            Field::Path => self.paths.push(text()?),
            Field::Paths => {
                let list = value.as_array().ok_or_else(odd)?;
                if list.len() > PATHS_LIMIT {
                    return Err(Refusal::new(format!(
                        "{key:?} names more than {PATHS_LIMIT} paths"
                    )));
                }
                for path in list {
                    self.paths.push(path.as_str().ok_or_else(odd)?.to_string());
                }
            }
            Field::Pattern => check_pattern(&text()?)?,
        }
        Ok(())
    }
}

/// Refuses a pattern that could leave the folder it is matched in. Groups can
/// spell `..` without holding it (`{.,x}{.,x}/`), and so can a dot with
/// wildcards (`.?/`, `.*./`), so both are allowed only in the last part.
fn check_pattern(pattern: &str) -> Result<(), Refusal> {
    let path = paths::vet(pattern)?;
    let group_then_folder = pattern
        .find(['{', '[', '('])
        .is_some_and(|at| pattern[at..].contains('/'));
    let dots_and_wildcards = pattern.rsplit('/').skip(1).any(|part| {
        part.starts_with('.')
            && part.contains(['*', '?'])
            && part.chars().all(|c| matches!(c, '.' | '*' | '?'))
    });
    if path.is_absolute()
        || pattern.contains("..")
        || pattern.contains('\\')
        || group_then_folder
        || dots_and_wildcards
    {
        return Err(Refusal::new(format!(
            "the pattern {pattern:?} could reach outside its folder"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TOOLS: [Tool; 4] = [
        Tool {
            name: "read",
            action: Action::Read,
            fields: &[("path", Field::Path), ("offset", Field::Shown)],
        },
        Tool {
            name: "edit",
            action: Action::Write,
            fields: &[("paths", Field::Paths)],
        },
        Tool {
            name: "glob",
            action: Action::Search,
            fields: &[("in", Field::Path), ("pattern", Field::Pattern)],
        },
        Tool {
            name: "bash",
            action: Action::Shell,
            fields: &[],
        },
    ];

    fn read(tool: &str, input: Value) -> Result<Call, Refusal> {
        Call::read(&TOOLS, tool, input)
    }

    #[test]
    fn known_tools_give_up_their_paths() {
        let call = read("read", json!({"path": "a", "offset": 3})).unwrap();
        assert_eq!(call.paths, ["a"]);
        let call = read("edit", json!({"paths": ["a", "b"]})).unwrap();
        assert_eq!(call.paths, ["a", "b"]);
        let call = read("glob", json!({"pattern": "src/**/*.{ts,rs}"})).unwrap();
        assert_eq!(call.paths, ["."]);
    }

    #[test]
    fn every_command_is_refused_whatever_its_fields_hold() {
        for input in [
            json!({"command": "true"}),
            json!({"command": "gh auth token", "dir": "src"}),
            json!({}),
            json!("true"),
        ] {
            let why = read("bash", input.clone()).unwrap_err().to_string();
            assert!(why.contains("may not run commands"), "{input}: {why}");
        }
    }

    #[test]
    fn a_call_names_at_most_64_paths() {
        let edit = |count| read("edit", json!({ "paths": vec!["a"; count] }));
        assert!(edit(64).is_ok());
        assert!(edit(65).is_err());
    }

    #[test]
    fn anything_unknown_is_refused() {
        for (tool, input) in [
            ("webfetch", json!({"path": "a"})),
            ("Read", json!({"path": "a"})),
            ("read", json!({"path": "a", "filePath": "b"})),
            ("read", json!({"path": ["a"]})),
            ("read", json!({"path": null})),
            ("read", json!({"offset": 1})),
            ("read", json!("a")),
            ("edit", json!({"paths": []})),
            ("edit", json!({"paths": ["a", 1]})),
        ] {
            assert!(read(tool, input.clone()).is_err(), "{tool} {input}");
        }
    }

    #[test]
    fn a_pattern_cant_leave_its_folder() {
        for pattern in [
            "../*",
            "/etc/*",
            "~/*",
            "a/../../b",
            "{.,x}{.,x}/b",
            "[.][.]/b",
            "\\.\\./b",
            ".?/b",
            "a/.*/b",
            ".*./b",
            ".?*./b",
        ] {
            let input = json!({ "pattern": pattern });
            assert!(read("glob", input).is_err(), "{pattern}");
        }
        for pattern in [".*", "./*.rs", ".github/*.yml", "*/.env.*"] {
            let input = json!({ "pattern": pattern });
            assert!(read("glob", input).is_ok(), "{pattern}");
        }
    }
}
