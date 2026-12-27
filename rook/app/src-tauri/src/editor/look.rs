//! How the editor looks, as the owner chose it; `prefs` keeps it. The names and
//! values are those of `src/lib/editor/look.svelte.ts`.

use std::sync::Arc;

use serde::Serialize;
use serde_json::Value;
use tauri::State;

use crate::prefs::{self, Store};

/// The first theme is the usual one.
const THEMES: [&str; 4] = ["dark", "rook", "dim", "contrast"];
const FONT_SIZES: [u64; 8] = [11, 12, 13, 14, 15, 16, 18, 20];
const TAB_WIDTHS: [u64; 3] = [2, 4, 8];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Look {
    theme: &'static str,
    font_size: u64,
    tab_width: u64,
    wrap: bool,
    line_numbers: bool,
    indent_guides: bool,
}

impl Default for Look {
    fn default() -> Look {
        Look {
            theme: THEMES[0],
            font_size: 13,
            tab_width: 4,
            wrap: false,
            line_numbers: true,
            indent_guides: true,
        }
    }
}

impl Look {
    /// Each value that is missing or makes no sense is the usual one.
    pub fn from_value(value: &Value) -> Look {
        let usual = Look::default();
        let number = |name: &str, known: &[u64], usual: u64| {
            let stored = value[name].as_u64();
            stored
                .filter(|stored| known.contains(stored))
                .unwrap_or(usual)
        };
        let switch = |name: &str, usual: bool| value[name].as_bool().unwrap_or(usual);
        let theme = THEMES
            .into_iter()
            .find(|theme| value["theme"].as_str() == Some(*theme));
        Look {
            theme: theme.unwrap_or(usual.theme),
            font_size: number("font_size", &FONT_SIZES, usual.font_size),
            tab_width: number("tab_width", &TAB_WIDTHS, usual.tab_width),
            wrap: switch("wrap", usual.wrap),
            line_numbers: switch("line_numbers", usual.line_numbers),
            indent_guides: switch("indent_guides", usual.indent_guides),
        }
    }
}

/// The editor's look as it is kept.
#[tauri::command]
pub async fn editor_look(prefs: State<'_, Arc<Store>>) -> Result<Look, String> {
    prefs::off_main(prefs, |prefs| Ok(prefs.now().editor)).await
}

/// Keeps a new look and returns it as kept.
#[tauri::command]
pub async fn editor_look_set(prefs: State<'_, Arc<Store>>, look: Value) -> Result<Look, String> {
    prefs::off_main(prefs, move |prefs| {
        let look = Look::from_value(&look);
        prefs
            .change(|prefs| prefs.editor = look)
            .map(|prefs| prefs.editor)
    })
    .await
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_value_that_makes_no_sense_is_the_usual_one_and_the_others_stay() {
        let chosen = json!({
            "theme": "dim", "font_size": 20, "tab_width": 2,
            "wrap": true, "line_numbers": false, "indent_guides": false,
        });
        let look = Look::from_value(&chosen);
        assert_eq!(serde_json::to_value(look).unwrap(), chosen);

        let usual = serde_json::to_value(Look::default()).unwrap();
        for name in usual.as_object().unwrap().keys() {
            for bad in [json!(null), json!("light"), json!(17), json!(-2), json!([])] {
                let mut damaged = chosen.clone();
                damaged[name] = bad.clone();
                let mut wanted = chosen.clone();
                wanted[name] = usual[name].clone();
                let read = serde_json::to_value(Look::from_value(&damaged)).unwrap();
                assert_eq!(read, wanted, "{name}: {bad}");
            }
        }
        for nothing in [json!(null), json!({}), json!("dim"), json!([1])] {
            assert_eq!(Look::from_value(&nothing), Look::default(), "{nothing}");
        }
    }

    /// The page offers what is kept here, and starts from the same usual look.
    #[test]
    fn the_page_has_the_same_lists_and_the_same_usual_look() {
        let page = include_str!("../../../src/lib/editor/look.svelte.ts");
        let between = |from: &str, to: &str| {
            let after = page.split_once(from).expect(from).1;
            after.split_once(to).expect(to).0
        };
        let themes: Vec<&str> = between("THEMES = {", "}")
            .split(',')
            .filter_map(|entry| Some(entry.split_once(':')?.0.trim()))
            .collect();
        assert_eq!(themes, THEMES);
        assert!(page.contains(&format!("FONT_SIZES = {FONT_SIZES:?} as const")));
        assert!(page.contains(&format!("TAB_WIDTHS = {TAB_WIDTHS:?} as const")));

        let block = between("USUAL: Readonly<Look> = {\n", "};");
        let usual = serde_json::to_value(Look::default()).unwrap();
        let usual = usual.as_object().unwrap();
        assert_eq!(block.lines().count(), usual.len());
        for (name, value) in usual {
            assert!(block.contains(&format!("  {name}: {value},\n")), "{name}");
        }
    }
}
