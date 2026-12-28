//! Tests for what Rook makes of a change an engine asks for, on files in a
//! temporary folder of its own. No process is started.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

use serde_json::{Value, json};

use super::testing::spread;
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
            engine: crate::memory::EngineKind::Local,
        };
        let call = Call::read(&TOOLS, tool, input).unwrap();
        match self.0.policy().judge(&session, call) {
            Verdict::Ask(approval) => *approval,
            Verdict::Refuse(why) => panic!("{why}"),
        }
    }

    /// What Rook makes of a write in a chat in `mode`.
    fn look(&self, mode: Mode, name: &str, content: &str) -> Result<Change, Refusal> {
        let input = json!({ "path": name, "content": content });
        of(&self.approval_in(mode, "write", input), &self.0.home())
            .map(|change| change.expect("a write is one"))
    }

    /// The change on the card of a chat that asks, which shows its lines.
    fn write(&self, name: &str, content: &str) -> Box<Proposal> {
        match self.look(Mode::AskAlways, name, content) {
            Ok(Change::Shown(proposal)) => proposal,
            other => panic!("{other:?}"),
        }
    }

    /// Why a change isn't shown, where that can depend on the file. A chat that
    /// asks gets a card that says it, without lines. One that reads without
    /// asking tells the model at once, also what to do about it.
    fn not_shown(&self, name: &str, content: &str) -> String {
        let told = self.look(Mode::ReadInFolder, name, content).unwrap_err();
        let told = told.to_string();
        let card = match self.look(Mode::AskAlways, name, content) {
            Ok(Change::Unshown(card)) => card.why_unshown,
            other => panic!("{other:?}"),
        };
        let advice = told.strip_prefix(&card);
        assert!(
            advice.is_some_and(|advice| advice.contains("by hand")),
            "{told:?} against {card:?}"
        );
        told
    }

    /// Why a write is refused at once in both modes: the call alone says it.
    fn refused(&self, name: &str, content: &str) -> String {
        let [asked, unasked] = Mode::ALL.map(|mode| {
            let why = self.look(mode, name, content).unwrap_err();
            why.to_string()
        });
        assert_eq!(asked, unasked);
        asked
    }
}

#[test]
fn a_change_keeps_what_was_there_and_the_bytes_asked_for() {
    let desk = Desk::new("proposal-change");
    let old = "\u{feff}one\r\ntwo\r\n";
    desk.put("note.txt", old.as_bytes());
    desk.set_mode("note.txt", 0o640);
    // A mark and a CRLF of its own, so that the text is taken as sent.
    let change = desk.write("note.txt", "\u{feff}one\nnew\r\ntwo");

    let before = change.before.as_ref().unwrap();
    assert_eq!(before.hash, <[u8; 32]>::from(Sha256::digest(old)));
    assert_eq!(before.mode, 0o640);
    let windows = Form {
        bom: true,
        ending: Ending::Windows,
        final_newline: Some(true),
    };
    assert_eq!(before.form, windows);
    assert_eq!(change.after, "\u{feff}one\nnew\r\ntwo".as_bytes());
    assert_eq!(change.kept, Kept::default());
    let as_sent = Form {
        bom: true,
        ending: Ending::Mixed,
        final_newline: Some(false),
    };
    assert_eq!(change.form, as_sent);
    assert_eq!((change.diff.added, change.diff.removed), (3, 2));
    assert!(!change.starts_programs);
    // A debug print holds none of the file.
    assert_eq!(format!("{change:?}"), "Proposal(private)");
    // Looking changes nothing.
    let kept = fs::read(desk.0.project().join("note.txt")).unwrap();
    assert_eq!(kept, old.as_bytes());
}

/// Each row but the first few differs from the first in one thing, which alone
/// decides whether the file's line breaks are put back.
#[test]
fn windows_line_breaks_are_kept_only_where_they_were_left_out() {
    let desk = Desk::new("proposal-breaks");
    const WINDOWS: &str = "a\r\nb\r\n";
    for (old, sent, written) in [
        // Kept, with a last line break or without one, as the text has it.
        (Some(WINDOWS), "a\nc\n", Some("a\r\nc\r\n")),
        (Some(WINDOWS), "a\nc", Some("a\r\nc")),
        (Some("a\r\nb"), "a\nc\n", Some("a\r\nc\r\n")),
        (Some(WINDOWS), "\n\nc\rd\n", Some("\r\n\r\nc\rd\r\n")),
        // A new file.
        (None, "a\nc\n", None),
        // The old file: both kinds of break, the other kind, none, nothing.
        (Some("a\r\nb\n"), "a\nc\n", None),
        (Some("a\nb\n"), "a\nc\n", None),
        (Some("a"), "a\nc\n", None),
        (Some(""), "a\nc\n", None),
        // The new text: no break, a CRLF beside an LF, only CRLF.
        (Some(WINDOWS), "a c", None),
        (Some(WINDOWS), "a\r\nc\n", None),
        (Some(WINDOWS), "a\r\nc\r\n", None),
    ] {
        let _ = fs::remove_file(desk.0.project().join("note.txt"));
        if let Some(old) = old {
            desk.put("note.txt", old.as_bytes());
        }
        let change = desk.write("note.txt", sent);
        let kept = Kept {
            windows_endings: written.is_some(),
            start_mark: false,
        };
        let written = written.unwrap_or(sent);
        assert_eq!(
            (change.after.as_slice(), change.kept),
            (written.as_bytes(), kept),
            "{old:?} {sent:?}"
        );
        // The diff and the form are of the same bytes.
        assert_eq!(change.form, Form::of(written.as_bytes()), "{old:?}");
    }
}

/// Then the diff is of what would be written: only the lines that differ.
#[test]
fn kept_line_breaks_change_no_line_by_themselves() {
    let desk = Desk::new("proposal-breaks-diff");
    desk.put("note.txt", b"one\r\ntwo\r\nthree\r\n");
    let change = desk.write("note.txt", "one\n2\nthree\n");
    assert_eq!((change.diff.added, change.diff.removed), (1, 1));
    // The window is told too, so that the card can say so.
    assert!(
        crate::chat::view::CardLines::from(&*change)
            .kept
            .windows_endings
    );
    // The file's own text without them is a change of nothing.
    let same = desk.write("note.txt", "one\ntwo\nthree\n");
    assert!(same.diff.hunks.is_empty() && same.kept.windows_endings);
    let why = desk.look(Mode::ReadInFolder, "note.txt", "one\ntwo\nthree\n");
    let why = why.unwrap_err().to_string();
    let said = "exactly this text with the file's Windows line breaks, which Rook keeps";
    assert!(why.contains(said), "{why}");
}

/// Whether they fit depends on the old file, so it is a card where each read
/// asks, and never an answer at once.
#[test]
fn what_is_over_a_mebibyte_with_the_files_line_breaks_is_not_shown() {
    let desk = Desk::new("proposal-breaks-large");
    desk.put("note.txt", b"a\r\n");
    // With the `\r` it gets, one is as long as the limit and one a byte longer.
    let fits = format!("{}\n", "x".repeat(SIZE_LIMIT - 2));
    let over = format!("{}\n", "x".repeat(SIZE_LIMIT - 1));
    assert_eq!(desk.write("note.txt", &fits).after.len(), SIZE_LIMIT);
    let why = desk.not_shown("note.txt", &over);
    assert!(
        why.contains("with the file's Windows line breaks") && why.contains("1 MiB"),
        "{why}"
    );
    // The same text is shown where the file's breaks aren't Windows'.
    desk.put("note.txt", b"a\n");
    assert_eq!(desk.write("note.txt", &over).after.len(), SIZE_LIMIT);
}

/// Each row but the first few differs from the first in one thing, which alone
/// decides whether the file's start mark is put back.
#[test]
fn a_start_mark_is_kept_only_where_it_was_left_out() {
    let desk = Desk::new("proposal-mark");
    const MARKED: &str = "\u{feff}a\n";
    for (old, sent, written) in [
        (Some(MARKED), "b\n", Some("\u{feff}b\n")),
        // A file that is only the mark, and a text with one further on, which
        // is a character like any other.
        (Some("\u{feff}"), "b", Some("\u{feff}b")),
        (Some(MARKED), "b\u{feff}\n", Some("\u{feff}b\u{feff}\n")),
        // A new file.
        (None, "b\n", None),
        // The old file: no mark, one that is not at its start, nothing.
        (Some("a\n"), "b\n", None),
        (Some("a\u{feff}\n"), "b\n", None),
        (Some(""), "b\n", None),
        // The new text: its own mark, nothing at all.
        (Some(MARKED), "\u{feff}b\n", None),
        (Some(MARKED), "", None),
        // A mark that the file doesn't have is the text's to add.
        (Some("a\n"), "\u{feff}a\n", None),
    ] {
        let _ = fs::remove_file(desk.0.project().join("note.txt"));
        if let Some(old) = old {
            desk.put("note.txt", old.as_bytes());
        }
        let change = desk.write("note.txt", sent);
        let kept = Kept {
            windows_endings: false,
            start_mark: written.is_some(),
        };
        let written = written.unwrap_or(sent);
        assert_eq!(
            (change.after.as_slice(), change.kept),
            (written.as_bytes(), kept),
            "{old:?} {sent:?}"
        );
        // The diff and the form are of the same bytes.
        assert_eq!(change.form, Form::of(written.as_bytes()), "{old:?}");
    }
}

/// Both are put back together, and neither changes a line by itself.
#[test]
fn a_start_mark_and_windows_line_breaks_are_kept_together() {
    let desk = Desk::new("proposal-mark-breaks");
    desk.put("note.txt", "\u{feff}one\r\ntwo\r\n".as_bytes());
    let both = Kept {
        windows_endings: true,
        start_mark: true,
    };
    let change = desk.write("note.txt", "one\n2\n");
    assert_eq!(change.after, "\u{feff}one\r\n2\r\n".as_bytes());
    assert_eq!((change.diff.added, change.diff.removed), (1, 1));
    // The window is told of both, so that the card can say each.
    assert_eq!(crate::chat::view::CardLines::from(&*change).kept, both);

    // The file's own text without what it lacks is a change of nothing.
    for (old, sent, with) in [
        (
            "\u{feff}one\r\ntwo\r\n",
            "one\ntwo\n",
            "Windows line breaks and invisible start mark",
        ),
        ("\u{feff}one\n", "one\n", "invisible start mark"),
    ] {
        desk.put("note.txt", old.as_bytes());
        assert!(desk.write("note.txt", sent).diff.hunks.is_empty());
        let why = desk.look(Mode::ReadInFolder, "note.txt", sent);
        let why = why.unwrap_err().to_string();
        let said = format!("exactly this text with the file's {with}, which Rook keeps");
        assert!(why.contains(&said), "{why}");
    }
}

/// The mark is part of the first line, so the lines the window gets show where
/// it stays, comes or goes.
#[test]
fn a_start_mark_shows_on_the_first_line_of_what_the_window_gets() {
    let desk = Desk::new("proposal-mark-lines");
    let lines = |old: &str, sent: &str| {
        desk.put("note.txt", old.as_bytes());
        let change = desk.write("note.txt", sent);
        let card = crate::chat::view::CardLines::from(&*change);
        let card = serde_json::to_value(card).unwrap();
        let lines = card["hunks"][0]["lines"].as_array().unwrap().iter();
        let said = |line: &Value, field: &str| line[field].as_str().unwrap().to_string();
        lines
            .map(|line| (said(line, "kind"), said(line, "text")))
            .collect::<Vec<_>>()
    };
    let line = |kind: &str, text: &str| (kind.to_string(), text.to_string());
    // Kept: the first line stands unchanged, with its mark.
    assert_eq!(
        lines("\u{feff}a\nb\n", "a\nc\n"),
        [
            line("context", "\u{feff}a"),
            line("removed", "b"),
            line("added", "c")
        ]
    );
    // Added by the text, and removed with all of it.
    assert_eq!(
        lines("a\n", "\u{feff}a\n"),
        [line("removed", "a"), line("added", "\u{feff}a")]
    );
    assert_eq!(lines("\u{feff}a\n", ""), [line("removed", "\u{feff}a")]);
}

/// As with line breaks: a card where each read asks, and never an answer at once.
#[test]
fn what_is_over_a_mebibyte_with_the_files_start_mark_is_not_shown() {
    let desk = Desk::new("proposal-mark-large");
    desk.put("note.txt", "\u{feff}a".as_bytes());
    // With the mark's three bytes, one is as long as the limit and one a byte longer.
    let (fits, over) = ("x".repeat(SIZE_LIMIT - 3), "x".repeat(SIZE_LIMIT - 2));
    assert_eq!(desk.write("note.txt", &fits).after.len(), SIZE_LIMIT);
    let why = desk.not_shown("note.txt", &over);
    assert!(
        why.contains("with the file's invisible start mark") && why.contains("1 MiB"),
        "{why}"
    );
    // The same text is shown where the file has no mark.
    desk.put("note.txt", b"a");
    assert_eq!(desk.write("note.txt", &over).after.len(), SIZE_LIMIT - 2);
}

#[test]
fn a_new_file_is_a_change_with_nothing_before_it() {
    let desk = Desk::new("proposal-new");
    let change = desk.write("new/note.txt", "a\nb\n");
    assert!(change.before.is_none());
    assert_eq!((change.diff.added, change.diff.removed), (2, 0));
    assert!(!desk.0.project().join("new").exists());
    // An empty new file is a change too.
    let empty = desk.write("empty.txt", "");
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
        let card = desk.write(name, content);
        assert!(card.before.is_some() && card.diff.hunks.is_empty());
        assert_eq!((card.diff.added, card.diff.removed), (0, 0));
        // Where the model may read the file anyway, it is told at once.
        let why = desk.look(Mode::ReadInFolder, name, content).unwrap_err();
        let why = why.to_string();
        // The file has no Windows line breaks, so none are said to be kept.
        let said = "already holds exactly this text, so there is nothing";
        assert!(why.contains(said), "{why}");
    }
    // A line break more is a change.
    desk.write("note.txt", "same\n\n");
    // So it is where reads don't ask, and so is a new file with nothing in it,
    // though its text is what nothing holds.
    for (name, content) in [("note.txt", "same\n\n"), ("new.txt", "")] {
        let change = desk.look(Mode::ReadInFolder, name, content);
        assert!(matches!(change, Ok(Change::Shown(_))), "{name}: {change:?}");
    }
}

/// A list of passwords is read only after a yes, so no change to one is told at
/// once by what it holds.
#[test]
fn a_change_to_a_password_list_tells_nothing_where_reads_go_unasked() {
    let desk = Desk::new("proposal-password-list");
    desk.put("passwords.csv", b"same\n");
    let change = desk.look(Mode::ReadInFolder, "passwords.csv", "same\n");
    assert!(matches!(change, Ok(Change::Shown(_))), "{change:?}");
}

#[test]
fn what_is_over_a_mebibyte_is_not_shown() {
    let desk = Desk::new("proposal-large");
    let full = "x".repeat(SIZE_LIMIT);
    let over = "x".repeat(SIZE_LIMIT + 1);
    desk.write("new.txt", &full);
    let why = desk.refused("new.txt", &over);
    assert!(
        why.contains("the new text") && why.contains("1 MiB"),
        "{why}"
    );
    desk.put("old.txt", full.as_bytes());
    desk.write("old.txt", "short");
    desk.put("old.txt", over.as_bytes());
    let why = desk.not_shown("old.txt", "short");
    assert!(why.contains("1 MiB"), "{why}");
}

#[test]
fn more_than_two_thousand_changed_lines_are_not_shown() {
    let desk = Desk::new("proposal-lines");
    desk.write("new.txt", &"x\n".repeat(LINE_LIMIT));
    // Also for a new file: that nothing is there is not told either.
    let why = desk.not_shown("new.txt", &"x\n".repeat(LINE_LIMIT + 1));
    assert!(why.contains("more than 2,000 lines"), "{why}");
    // Removed and added lines count together.
    desk.put("old.txt", "a\n".repeat(1000).as_bytes());
    desk.write("old.txt", &"b\n".repeat(1000));
    let why = desk.not_shown("old.txt", &"b\n".repeat(1001));
    assert!(why.contains("more than 2,000 lines"), "{why}");
}

#[test]
fn a_change_that_takes_too_long_to_compare_is_not_shown() {
    let desk = Desk::new("proposal-work");
    let (old, new) = spread();
    desk.put("note.txt", old.as_bytes());
    let why = desk.not_shown("note.txt", &new);
    assert!(why.contains("takes too long"), "{why}");
}

#[test]
fn more_than_ten_thousand_unseen_characters_are_not_shown() {
    let desk = Desk::new("proposal-unseen");
    // Over two lines, whose tabs and Windows endings don't count.
    let text = |second| {
        let first = "\u{200b}".repeat(UNSEEN_LIMIT / 2);
        format!("{first}\t\r\n{}\t\r\n", "\u{1b}".repeat(second))
    };
    desk.write("new.txt", &text(UNSEEN_LIMIT / 2));
    let why = desk.not_shown("new.txt", &text(UNSEEN_LIMIT / 2 + 1));
    let said = "more than 10,000 characters that can't be seen";
    assert!(why.contains(said), "{why}");
    // Spaces and blanks that look like others are marked too.
    for blank in ['\u{a0}', '\u{3000}', '\u{2800}', '\u{fe0f}', '\u{fffb}'] {
        let text = blank.to_string().repeat(UNSEEN_LIMIT + 1);
        let why = desk.not_shown("new.txt", &text);
        assert!(why.contains("can't be seen"), "{blank:?}: {why}");
    }
    let spaces = " ".repeat(UNSEEN_LIMIT + 1);
    desk.write("new.txt", &spaces);
    // A `\r` with no line break after it is no Windows ending, so it counts.
    let lone = format!("{}\r", "\u{1b}".repeat(UNSEEN_LIMIT));
    let why = desk.not_shown("new.txt", &lone);
    assert!(why.contains("characters that can't be seen"), "{why}");
}

/// Letters that pass for others are boxed like what can't be seen.
#[test]
fn letters_that_pass_for_others_count_with_what_cant_be_seen() {
    let desk = Desk::new("proposal-letters");
    // One Latin letter makes the word's Cyrillic ones pass for Latin ones.
    let mixed = |count| format!("a{}", "\u{430}".repeat(count));
    desk.write("new.txt", &mixed(UNSEEN_LIMIT));
    let why = desk.not_shown("new.txt", &mixed(UNSEEN_LIMIT + 1));
    assert!(why.contains("only look like others"), "{why}");
    // They add up with what can't be seen.
    let both = format!("{} \u{200b}", mixed(UNSEEN_LIMIT));
    desk.not_shown("new.txt", &both);
    // Text in one alphabet counts for nothing.
    desk.write("new.txt", &"\u{430}".repeat(UNSEEN_LIMIT + 1));
}

/// Each is drawn on its own, and far too many of them froze the window.
#[test]
fn more_than_thirty_thousand_runs_of_tabs_and_right_to_left_letters_are_not_shown() {
    let desk = Desk::new("proposal-apart");
    for unit in ["\u{5d0} ", "x\t"] {
        desk.write("new.txt", &unit.repeat(APART_LIMIT));
        let why = desk.not_shown("new.txt", &unit.repeat(APART_LIMIT + 1));
        assert!(why.contains("more than 30,000 separate groups"), "{why}");
    }
    // Both kinds count together, and so do the lines.
    let half = APART_LIMIT / 2;
    let both = |more| format!("{}\n{}", "x\t".repeat(half), "\u{5d0} ".repeat(half + more));
    desk.write("new.txt", &both(0));
    desk.not_shown("new.txt", &both(1));
    // A run counts once, however long it is, and a removed line's runs count.
    desk.write("new.txt", &"\u{5d0}".repeat(APART_LIMIT + 1));
    desk.put("note.txt", "x\t".repeat(APART_LIMIT + 1).as_bytes());
    desk.not_shown("note.txt", "x");
}

/// The card marks them in every line it shows, not only in the new ones.
#[test]
fn unseen_characters_in_removed_and_unchanged_lines_count_too() {
    let desk = Desk::new("proposal-unseen-old");
    let marks = |count| "\u{200b}".repeat(count);
    for (count, shown) in [(UNSEEN_LIMIT, true), (UNSEEN_LIMIT + 1, false)] {
        desk.put("note.txt", format!("{}\nb\n", marks(count)).as_bytes());
        // The marked line goes, or stays beside the one that changes.
        for content in ["b\n".to_string(), format!("{}\nc\n", marks(count))] {
            let change = desk.look(Mode::AskAlways, "note.txt", &content);
            assert_eq!(matches!(change, Ok(Change::Shown(_))), shown, "{count}");
        }
    }
}

#[test]
fn only_plain_utf8_text_is_shown() {
    let desk = Desk::new("proposal-binary");
    desk.put("nul.bin", b"a\0b");
    desk.put("latin1.txt", b"caf\xe9\n");
    for name in ["nul.bin", "latin1.txt"] {
        let why = desk.not_shown(name, "text");
        assert!(why.contains("not a UTF-8 text file"), "{name}: {why}");
    }
    let why = desk.refused("new.txt", "a\0b");
    assert!(why.contains("NUL byte"), "{why}");
    // A debug print names no file.
    let change = desk.look(Mode::AskAlways, "latin1.txt", "text").unwrap();
    assert_eq!(format!("{change:?}"), "Unshown(Unshown(private))");
}

#[test]
fn a_call_that_cant_be_shown_as_one_files_change_is_refused() {
    let desk = Desk::new("proposal-odd");
    let without = desk.approval("write", json!({ "path": "note.txt" }));
    let why = of(&without, &desk.0.home()).unwrap_err().to_string();
    assert!(why.contains("lacks the whole new text"), "{why}");
    let two = desk.approval("move", json!({ "paths": ["a", "b"], "content": "x" }));
    let why = of(&two, &desk.0.home()).unwrap_err().to_string();
    assert!(why.contains("one file in each change"), "{why}");
    desk.put("note.txt", b"x");
    let read = desk.approval("read", json!({ "path": "note.txt" }));
    assert!(of(&read, &desk.0.home()).unwrap().is_none());
}

#[test]
fn a_file_that_changed_place_since_it_was_judged_is_not_read() {
    let desk = Desk::new("proposal-swapped");
    let note = desk.0.project().join("note.txt");
    let other = desk.0.project().join("other.txt");
    // Another file takes the judged one's place, or a link does.
    let another = || fs::rename(&other, &note).unwrap();
    let a_link = || {
        fs::remove_file(&note).unwrap();
        symlink(&other, &note).unwrap();
    };
    let cases: [(&dyn Fn(), &str, &str); 2] = [
        (
            &another,
            "changed while Rook looked at it.",
            " Ask for it again",
        ),
        // What the kernel says of a link it was told not to follow.
        (&a_link, "(os error 40).", ""),
    ];
    for (swap, said, advice) in cases {
        // Where each read asks, this too waits for the owner: a card without
        // lines, which says what is so and not what a model should do.
        for mode in Mode::ALL {
            let _ = fs::remove_file(&note);
            desk.put("note.txt", b"judged");
            desk.put("other.txt", b"another file");
            let input = json!({ "path": "note.txt", "content": "new" });
            let approval = desk.approval_in(mode, "write", input);
            swap();
            match of(&approval, &desk.0.home()) {
                Ok(Some(Change::Unshown(card))) if mode == Mode::AskAlways => {
                    let why = card.why_unshown;
                    assert!(why.ends_with(said), "{why}");
                }
                Err(why) if mode == Mode::ReadInFolder => {
                    let why = why.to_string();
                    assert!(why.ends_with(&format!("{said}{advice}")), "{why}");
                }
                other => panic!("{mode:?}: {other:?}"),
            }
        }
    }
}

#[test]
fn that_a_change_is_impossible_is_said_only_on_a_card() {
    let desk = Desk::new("proposal-impossible");
    desk.put("note.txt", b"old\n");
    desk.set_mode("note.txt", 0o444);
    let too_large = "x".repeat(SIZE_LIMIT + 1);
    for mode in Mode::ALL {
        match desk.look(mode, "note.txt", "new\n") {
            Ok(Change::Unshown(card)) => {
                assert_eq!(card.why_unshown, "The file is read-only.");
                assert!(card.is_impossible);
            }
            other => panic!("{mode:?}: {other:?}"),
        }
        // What is answered at once says nothing of it.
        let told = desk.look(mode, "note.txt", &too_large).unwrap_err();
        assert!(!told.to_string().contains("read-only"), "{told}");
    }
    let same = desk.look(Mode::ReadInFolder, "note.txt", "old\n");
    let told = same.unwrap_err().to_string();
    assert!(told.contains("already holds exactly this text"), "{told}");
    // Where each read asks, that waits for the owner, and says why it never could.
    let same = desk.look(Mode::AskAlways, "note.txt", "old\n");
    assert!(matches!(same, Ok(Change::Unshown(card)) if card.is_impossible));
    // Lines that can't be shown keep their own reason.
    desk.put("data", b"\0");
    desk.set_mode("data", 0o444);
    match desk.look(Mode::AskAlways, "data", "new\n") {
        Ok(Change::Unshown(card)) => assert!(!card.is_impossible, "{}", card.why_unshown),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_file_that_can_start_programs_is_marked() {
    let desk = Desk::new("proposal-starts");
    desk.put("tool", b"plain\n");
    desk.set_mode("tool", 0o755);
    assert!(desk.write("tool", "changed\n").starts_programs);
    assert!(desk.write("Makefile", "all:\n").starts_programs);
    assert!(desk.write("new", "#!/bin/sh\n").starts_programs);
    // A script now, whatever it would hold afterwards.
    desk.put("old", b"#!/bin/sh\n");
    assert!(desk.write("old", "plain\n").starts_programs);
    assert!(!desk.write("new.txt", "plain\n").starts_programs);
    // Also when Rook keeps the start mark in front of a new text that is a script.
    desk.put("marked", "\u{feff}plain\n".as_bytes());
    assert!(desk.write("marked", "#!/bin/sh\n").starts_programs);
    // And of an old script behind a start mark, whatever it would hold.
    desk.put("marked-script", "\u{feff}#!/bin/sh\n".as_bytes());
    assert!(desk.write("marked-script", "plain\n").starts_programs);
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
