//! Tests for what Rook makes of a change an engine asks for, on files in a
//! temporary folder of its own. No process is started.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use serde_json::{Value, json};

use super::*;
use crate::policy::testing::Scratch;
use crate::policy::{Call, Field, Mode, Session, Tool, Verdict};

const TOOLS: [Tool; 3] = [
    Tool {
        name: "write",
        action: Action::Write,
        fields: &[("path", Field::Path), ("content", Field::Content)],
    },
    Tool {
        name: "move",
        action: Action::Write,
        fields: &[("paths", Field::Paths), ("content", Field::Content)],
    },
    Tool {
        name: "read",
        action: Action::Read,
        fields: &[("path", Field::Path)],
    },
];

struct Desk(Scratch);

impl Desk {
    fn new(name: &str) -> Desk {
        let scratch = Scratch::new(name);
        scratch.dir(&scratch.project());
        Desk(scratch)
    }

    fn put(&self, name: &str, bytes: &[u8]) {
        let path = self.0.project().join(name);
        self.0.file(&path, "");
        fs::write(path, bytes).unwrap();
    }

    fn set_mode(&self, name: &str, mode: u32) {
        let path = self.0.project().join(name);
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn approval(&self, tool: &str, input: Value) -> Approval {
        self.approval_in(Mode::AskAlways, tool, input)
    }

    fn approval_in(&self, mode: Mode, tool: &str, input: Value) -> Approval {
        let session = Session {
            folder: self.0.project(),
            mode,
        };
        let call = Call::read(&TOOLS, tool, input).unwrap();
        match self.0.policy().judge(&session, call) {
            Verdict::Ask(approval) => *approval,
            Verdict::Refuse(why) => panic!("{why}"),
        }
    }

    fn write(&self, name: &str, content: &str) -> Result<Box<Proposal>, Refusal> {
        let input = json!({ "path": name, "content": content });
        of(&self.approval("write", input)).map(|proposal| proposal.expect("a write is a change"))
    }

    fn refused(&self, name: &str, content: &str) -> String {
        self.write(name, content).unwrap_err().to_string()
    }
}

#[test]
fn a_change_keeps_what_was_there_and_the_bytes_asked_for() {
    let desk = Desk::new("proposal-change");
    let old = "\u{feff}one\r\ntwo\r\n";
    desk.put("note.txt", old.as_bytes());
    desk.set_mode("note.txt", 0o640);
    let change = desk.write("note.txt", "one\ntwo").unwrap();

    let before = change.before.as_ref().unwrap();
    assert_eq!(before.hash, <[u8; 32]>::from(Sha256::digest(old)));
    assert_eq!(before.mode, 0o640);
    let windows = Form {
        bom: true,
        ending: Ending::Windows,
        final_newline: Some(true),
    };
    assert_eq!(before.form, windows);
    assert_eq!(change.after, b"one\ntwo");
    let plain = Form {
        bom: false,
        ending: Ending::Unix,
        final_newline: Some(false),
    };
    assert_eq!(change.form, plain);
    assert_eq!((change.diff.added, change.diff.removed), (2, 2));
    assert!(!change.starts_programs);
    // A debug print holds none of the file.
    assert_eq!(format!("{change:?}"), "Proposal(private)");
    // Looking changes nothing.
    let kept = fs::read(desk.0.project().join("note.txt")).unwrap();
    assert_eq!(kept, old.as_bytes());
}

#[test]
fn a_new_file_is_a_change_with_nothing_before_it() {
    let desk = Desk::new("proposal-new");
    let change = desk.write("new/note.txt", "a\nb\n").unwrap();
    assert!(change.before.is_none());
    assert_eq!((change.diff.added, change.diff.removed), (2, 0));
    assert!(!desk.0.project().join("new").exists());
    // An empty new file is a change too.
    let empty = desk.write("empty.txt", "").unwrap();
    assert!(empty.before.is_none() && empty.diff.hunks.is_empty());
}

#[test]
fn that_nothing_would_change_is_told_only_where_a_read_needs_no_card() {
    let desk = Desk::new("proposal-same");
    desk.put("note.txt", b"same\n");
    desk.put("empty.txt", b"");
    for (name, content) in [("note.txt", "same\n"), ("empty.txt", "")] {
        // Where each read asks, the sentence would confirm a guess about the
        // file without the owner seeing anything, so they get a card instead.
        let card = desk.write(name, content).unwrap();
        assert!(card.before.is_some() && card.diff.hunks.is_empty());
        assert_eq!((card.diff.added, card.diff.removed), (0, 0));
        // Where the model may read the file anyway, it is told at once.
        let input = json!({ "path": name, "content": content });
        let why = of(&desk.approval_in(Mode::ReadInFolder, "write", input)).unwrap_err();
        let why = why.to_string();
        assert!(why.contains("already holds exactly this text"), "{why}");
    }
    // A line break more is a change.
    assert!(desk.write("note.txt", "same\n\n").is_ok());
    // So is a new file with nothing in it, though its text is what nothing holds.
    let input = json!({ "path": "new.txt", "content": "" });
    let card = of(&desk.approval_in(Mode::ReadInFolder, "write", input)).unwrap();
    assert!(card.unwrap().before.is_none());
}

#[test]
fn what_is_over_a_mebibyte_is_not_shown() {
    let desk = Desk::new("proposal-large");
    let full = "x".repeat(SIZE_LIMIT);
    let over = "x".repeat(SIZE_LIMIT + 1);
    assert!(desk.write("new.txt", &full).is_ok());
    let why = desk.refused("new.txt", &over);
    assert!(
        why.contains("the new text") && why.contains("1 MiB"),
        "{why}"
    );
    desk.put("old.txt", full.as_bytes());
    assert!(desk.write("old.txt", "short").is_ok());
    desk.put("old.txt", over.as_bytes());
    let why = desk.refused("old.txt", "short");
    assert!(why.contains("1 MiB") && why.contains("by hand"), "{why}");
}

#[test]
fn more_than_two_thousand_changed_lines_are_not_shown() {
    let desk = Desk::new("proposal-lines");
    assert!(desk.write("new.txt", &"x\n".repeat(LINE_LIMIT)).is_ok());
    let why = desk.refused("new.txt", &"x\n".repeat(LINE_LIMIT + 1));
    assert!(why.contains("more than 2,000 lines"), "{why}");
    // Removed and added lines count together.
    desk.put("old.txt", "a\n".repeat(1000).as_bytes());
    assert!(desk.write("old.txt", &"b\n".repeat(1000)).is_ok());
    let why = desk.refused("old.txt", &"b\n".repeat(1001));
    assert!(why.contains("more than 2,000 lines"), "{why}");
}

#[test]
fn more_than_ten_thousand_unseen_characters_are_not_shown() {
    let desk = Desk::new("proposal-unseen");
    // Over two lines, whose tabs and Windows endings don't count.
    let text = |second| {
        let first = "\u{200b}".repeat(UNSEEN_LIMIT / 2);
        format!("{first}\t\r\n{}\t\r\n", "\u{1b}".repeat(second))
    };
    desk.write("new.txt", &text(UNSEEN_LIMIT / 2)).unwrap();
    let why = desk.refused("new.txt", &text(UNSEEN_LIMIT / 2 + 1));
    let said = "more than 10,000 characters that can't be seen";
    assert!(why.contains(said), "{why}");
    // Spaces and blanks that look like others are marked too.
    for blank in ['\u{a0}', '\u{3000}', '\u{2800}', '\u{fe0f}', '\u{fffb}'] {
        let text = blank.to_string().repeat(UNSEEN_LIMIT + 1);
        let why = desk.refused("new.txt", &text);
        assert!(why.contains("can't be seen"), "{blank:?}: {why}");
    }
    let spaces = " ".repeat(UNSEEN_LIMIT + 1);
    desk.write("new.txt", &spaces).unwrap();
    // A `\r` with no line break after it is no Windows ending, so it counts.
    let lone = format!("{}\r", "\u{1b}".repeat(UNSEEN_LIMIT));
    let why = desk.refused("new.txt", &lone);
    assert!(why.contains("characters that can't be seen"), "{why}");
}

#[test]
fn only_plain_utf8_text_is_shown() {
    let desk = Desk::new("proposal-binary");
    desk.put("nul.bin", b"a\0b");
    desk.put("latin1.txt", b"caf\xe9\n");
    for name in ["nul.bin", "latin1.txt"] {
        let why = desk.refused(name, "text");
        assert!(why.contains("not a UTF-8 text file"), "{name}: {why}");
    }
    let why = desk.refused("new.txt", "a\0b");
    assert!(why.contains("NUL byte"), "{why}");
}

#[test]
fn a_call_that_cant_be_shown_as_one_files_change_is_refused() {
    let desk = Desk::new("proposal-odd");
    let without = desk.approval("write", json!({ "path": "note.txt" }));
    let why = of(&without).unwrap_err().to_string();
    assert!(why.contains("lacks the whole new text"), "{why}");
    let two = desk.approval("move", json!({ "paths": ["a", "b"], "content": "x" }));
    let why = of(&two).unwrap_err().to_string();
    assert!(why.contains("one file in each change"), "{why}");
    desk.put("note.txt", b"x");
    let read = desk.approval("read", json!({ "path": "note.txt" }));
    assert!(of(&read).unwrap().is_none());
}

#[test]
fn a_file_that_changed_place_since_it_was_judged_is_not_read() {
    let desk = Desk::new("proposal-swapped");
    desk.put("note.txt", b"judged");
    let input = json!({ "path": "note.txt", "content": "new" });
    let approval = desk.approval("write", input);
    desk.put("other.txt", b"another file");
    let project = desk.0.project();
    fs::rename(project.join("other.txt"), project.join("note.txt")).unwrap();
    let why = of(&approval).unwrap_err().to_string();
    assert!(why.contains("changed while Rook looked"), "{why}");
}

#[test]
fn a_file_that_can_start_programs_is_marked() {
    let desk = Desk::new("proposal-starts");
    desk.put("tool", b"plain\n");
    desk.set_mode("tool", 0o755);
    assert!(desk.write("tool", "changed\n").unwrap().starts_programs);
    assert!(desk.write("Makefile", "all:\n").unwrap().starts_programs);
    assert!(desk.write("new", "#!/bin/sh\n").unwrap().starts_programs);
    // A script now, whatever it would hold afterwards.
    desk.put("old", b"#!/bin/sh\n");
    assert!(desk.write("old", "plain\n").unwrap().starts_programs);
    assert!(!desk.write("new.txt", "plain\n").unwrap().starts_programs);
}

#[test]
fn a_texts_form_tells_its_mark_its_line_endings_and_its_end() {
    for (text, bom, ending, final_newline) in [
        ("", false, Ending::None, None),
        ("a", false, Ending::None, Some(false)),
        ("a\r", false, Ending::None, Some(false)),
        ("a\n", false, Ending::Unix, Some(true)),
        ("a\r\n", false, Ending::Windows, Some(true)),
        ("a\nb\r\n", false, Ending::Mixed, Some(true)),
        ("a\r\nb", false, Ending::Windows, Some(false)),
        ("\u{feff}a\n", true, Ending::Unix, Some(true)),
        ("a\u{feff}\n", false, Ending::Unix, Some(true)),
    ] {
        let expected = Form {
            bom,
            ending,
            final_newline,
        };
        assert_eq!(Form::of(text.as_bytes()), expected, "{text:?}");
    }
}
