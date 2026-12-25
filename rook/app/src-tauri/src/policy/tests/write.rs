//! Tests for what a yes to a new file lets Rook write (#59).

use std::ffi::OsString;

use super::*;
use crate::change::{Before, Diff, Ending, Form, Kept, Proposal};

const BYTES: &[u8] = b"one\ntwo\n";
const NO_CHANGE: &str =
    "Rook changes a file only from a card that shows the change, so nothing was changed";

/// What a card would hold for a new file with `BYTES`.
fn proposal() -> Proposal {
    Proposal {
        before: None,
        after: BYTES.to_vec(),
        kept: Kept::default(),
        form: Form {
            bom: false,
            ending: Ending::Unix,
            final_newline: Some(true),
        },
        diff: Diff {
            hunks: Vec::new(),
            added: 2,
            removed: 0,
        },
        starts_programs: false,
    }
}

/// Why `approval` gives no order for `proposal`.
fn refused(policy: &Policy, approval: Approval, proposal: &Proposal) -> String {
    match policy.approve_change(approval, proposal) {
        Ok(_) => panic!("there is an order to write"),
        Err(why) => why.to_string(),
    }
}

#[test]
fn the_order_holds_the_cards_bytes_and_the_folders_still_to_make() {
    let s = Scratch::new("order");
    let project = s.project();
    s.dir(&project.join("a"));
    let policy = s.policy();
    let card = ask(&policy, &project, "write", "a/b/c/new.txt");
    let order = policy.approve_change(card, &proposal()).unwrap();
    let file = order.file();
    assert_eq!(file.bytes, BYTES);
    assert_eq!(file.chat_folder, project);
    assert_eq!(file.below, Path::new("a/b/c/new.txt"));
    assert_eq!(file.folder.below(), Path::new("a"));
    assert_eq!(file.missing, [OsString::from("b"), "c".into()]);
    assert_eq!(file.name, OsString::from("new.txt"));
    assert_eq!(file.asked_path, "a/b/c/new.txt");
    assert_eq!((file.added, file.removed), (2, 0));
}

#[test]
fn a_yes_by_the_mode_writes_nothing() {
    let s = Scratch::new("order-mode");
    let policy = s.policy();
    let mut card = ask(&policy, &s.project(), "write", "new.txt");
    card.by_mode = true;
    let why = refused(&policy, card, &proposal());
    assert!(why.contains("came into what it reads"), "{why}");
}

#[test]
fn a_call_that_is_no_write_writes_nothing() {
    let s = Scratch::new("order-read");
    let policy = s.policy();
    let card = ask(&policy, &s.project(), "read", "new.txt");
    assert_eq!(refused(&policy, card, &proposal()), NO_CHANGE);
}

#[test]
fn a_write_that_names_two_files_writes_nothing() {
    let s = Scratch::new("order-two");
    let policy = s.policy();
    let patch = Tool {
        name: "patch",
        action: Action::Write,
        fields: &[("paths", Field::Paths)],
    };
    let input = json!({ "paths": ["a.txt", "b.txt"] });
    let call = Call::read(&[patch], "patch", input).unwrap();
    let Verdict::Ask(card) = policy.judge(&session(&s.project()), call) else {
        panic!("refused");
    };
    assert_eq!(refused(&policy, *card, &proposal()), NO_CHANGE);
}

/// The rules let no card name a file outside the chat's folder. The yes holds
/// to that by itself too.
#[test]
fn a_file_outside_the_chats_folder_writes_nothing() {
    let s = Scratch::new("order-outside");
    let project = s.project();
    let outside = project.parent().unwrap().join("other.txt");
    let policy = s.policy().asking_outside();
    let card = ask(&policy, &project, "write", outside.to_str().unwrap());
    assert_eq!(refused(&policy, card, &proposal()), NO_CHANGE);
}

#[test]
fn the_order_for_a_file_that_is_there_holds_what_the_card_read_of_it() {
    let s = Scratch::new("order-there");
    let project = s.project();
    s.file(&project.join("note.txt"), "x");
    let policy = s.policy();
    let card = ask(&policy, &project, "write", "note.txt");
    let proposal = Proposal {
        before: Some(Before {
            hash: [7; 32],
            size: 1,
            mode: 0o640,
            form: proposal().form,
            file: (1, 2),
        }),
        ..proposal()
    };
    let order = policy.approve_change(card, &proposal).unwrap();
    let file = order.file();
    let before = file.before.as_ref().unwrap();
    assert_eq!(
        (before.hash, before.mode, before.file),
        ([7; 32], 0o640, (1, 2))
    );
    assert_eq!(file.home, policy.home());
    assert_eq!(file.name, OsString::from("note.txt"));
    assert!(file.missing.is_empty());
}

#[test]
fn a_file_that_appeared_after_the_card_stops_the_order() {
    let s = Scratch::new("order-appeared");
    let project = s.project();
    let policy = s.policy();
    let card = ask(&policy, &project, "write", "new.txt");
    s.file(&project.join("new.txt"), "theirs");
    let why = refused(&policy, card, &proposal());
    assert!(why.contains("a file changed place"), "{why}");
}

#[test]
fn a_rule_that_came_after_the_card_stops_the_order() {
    let s = Scratch::new("order-rule");
    let project = s.project();
    s.repository(&project, "");
    s.dir(&project.join("ci"));
    let policy = s.policy();
    let card = ask(&policy, &project, "write", "ci/new");
    s.file(&project.join(".git/config"), "[core]\n\thooksPath = ci\n");
    let why = refused(&policy, card, &proposal());
    assert!(why.contains("belongs to Git"), "{why}");
}
