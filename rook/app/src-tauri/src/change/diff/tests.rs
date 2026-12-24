//! Tests for Rook's line diff, against the old text and a slow, plain count of
//! the lines two texts share.

use super::*;
use crate::change::Form;
use crate::chat::view::CardLines;

const NO_LIMIT: usize = usize::MAX;

fn of(old: &str, new: &str) -> Diff {
    diff(old.as_bytes(), new.as_bytes(), NO_LIMIT).unwrap()
}

/// Each line of a diff as one word: its sign, its numbers and its text.
fn shown(diff: &Diff) -> Vec<String> {
    let number = |at: Option<u32>| at.map_or("-".to_string(), |at| at.to_string());
    let lines = diff.hunks.iter().flat_map(|hunk| &hunk.lines);
    lines
        .map(|line| {
            let sign = match line.kind {
                LineKind::Context => ' ',
                LineKind::Added => '+',
                LineKind::Removed => '-',
            };
            let text = String::from_utf8_lossy(&line.bytes).replace('\r', "<cr>");
            let end = if line.no_newline { "<eof>" } else { "" };
            format!(
                "{sign}{},{} {text}{end}",
                number(line.old),
                number(line.new)
            )
        })
        .collect()
}

/// Each hunk's place: old start and lines, new start and lines.
fn places(diff: &Diff) -> Vec<(u32, u32, u32, u32)> {
    diff.hunks
        .iter()
        .map(|h| (h.old_start, h.old_lines, h.new_start, h.new_lines))
        .collect()
}

#[test]
fn a_changed_line_stands_between_the_lines_around_it() {
    let diff = of(
        "1\n2\n3\n4\n5\n6\n7\n8\n9\n",
        "1\n2\n3\n4\nfive\n6\n7\n8\n9\n",
    );
    assert_eq!((diff.added, diff.removed), (1, 1));
    assert_eq!(places(&diff), [(2, 7, 2, 7)]);
    let expected = [
        " 2,2 2",
        " 3,3 3",
        " 4,4 4",
        "-5,- 5",
        "+-,5 five",
        " 6,6 6",
        " 7,7 7",
        " 8,8 8",
    ];
    assert_eq!(shown(&diff), expected);
}

#[test]
fn a_new_and_an_emptied_text_name_the_line_before_the_empty_side() {
    let created = of("", "a\nb\n");
    assert_eq!((created.added, created.removed), (2, 0));
    assert_eq!(places(&created), [(0, 0, 1, 2)]);
    assert_eq!(shown(&created), ["+-,1 a", "+-,2 b"]);
    let emptied = of("a\nb\n", "");
    assert_eq!((emptied.added, emptied.removed), (0, 2));
    assert_eq!(places(&emptied), [(1, 2, 0, 0)]);
}

#[test]
fn equal_texts_have_no_hunk() {
    for text in ["", "a", "a\nb\n"] {
        let diff = of(text, text);
        assert_eq!((diff.added, diff.removed), (0, 0), "{text:?}");
        assert!(diff.hunks.is_empty(), "{text:?}");
    }
}

#[test]
fn a_line_break_at_the_end_is_part_of_its_line() {
    assert_eq!(shown(&of("a", "a\n")), ["-1,- a<eof>", "+-,1 a"]);
    assert_eq!(shown(&of("a\n", "a")), ["-1,- a", "+-,1 a<eof>"]);
    assert_eq!(shown(&of("a\r\n", "a\n")), ["-1,- a<cr>", "+-,1 a"]);
}

#[test]
fn changes_share_a_hunk_while_their_context_touches() {
    let text = |marks: [usize; 2], mark: &str| -> String {
        let line = |n: usize| {
            let changed = marks.contains(&n);
            format!("{n}{}\n", if changed { mark } else { "" })
        };
        (1..=30).map(line).collect()
    };
    // Six unchanged lines between them still join, seven don't.
    let joined = of(&text([5, 12], ""), &text([5, 12], "!"));
    assert_eq!(places(&joined), [(2, 14, 2, 14)]);
    let apart = of(&text([5, 13], ""), &text([5, 13], "!"));
    assert_eq!(places(&apart), [(2, 7, 2, 7), (10, 7, 10, 7)]);
}

#[test]
fn only_changed_lines_count_towards_the_limit() {
    let kept = "same\n".repeat(50);
    let old = format!("{kept}a\nb\n{kept}");
    let new = format!("{kept}c\nd\n{kept}");
    let diff_at = |limit| diff(old.as_bytes(), new.as_bytes(), limit);
    let found = diff_at(4).ok().unwrap();
    assert_eq!((found.added, found.removed), (2, 2));
    assert!(matches!(diff_at(3), Err(TooMuch::Lines)));
    assert!(matches!(diff(b"", b"a\nb\n", 1), Err(TooMuch::Lines)));
    assert!(diff(b"a\nb\n", b"", 2).is_ok());
    assert!(diff(b"a\n", b"a\n", 0).is_ok());
    // The same lines in another order: only the search can tell.
    let moved = diff(b"a\nb\nc\n", b"c\nb\na\n", 3);
    assert!(matches!(moved, Err(TooMuch::Lines)));
}

#[test]
fn lines_that_no_line_matches_are_counted_without_a_search() {
    let (old, new, unmatched) = numbered(&[b"a", b"a", b"b"], &[b"b", b"c", b"a", b"c"]);
    assert_eq!((old, new, unmatched), (vec![0, 0, 1], vec![1, 2, 0, 2], 3));
}

#[test]
fn a_search_that_would_take_too_long_is_given_up() {
    // A block of two lines moved past three: the search passes the three.
    let within = |work| diff_within(b"x\ny\na\nb\nc\n", b"a\nb\nc\nx\ny\n", 4, work);
    assert!(within(100).is_ok());
    assert!(matches!(within(2), Err(TooMuch::Work)));
    // Too many lines that match nothing are refused before any search.
    let unlike = diff_within(b"k\na\n", b"c\nk\nb\n", 1, 0);
    assert!(matches!(unlike, Err(TooMuch::Lines)));
}

/// The text that the hunks make of `old`, checking each line's numbers.
fn applied(old: &[u8], diff: &Diff) -> Vec<u8> {
    let old = lines_of(old);
    let (mut new, mut old_at, mut new_at) = (Vec::new(), 0, 0);
    for hunk in &diff.hunks {
        // A side without lines names the line before it.
        let from = hunk.old_start as usize - usize::from(hunk.old_lines > 0);
        new.extend(old[old_at..from].concat());
        new_at += from - old_at;
        old_at = from;
        for line in &hunk.lines {
            let mut whole = line.bytes.clone();
            if !line.no_newline {
                whole.push(b'\n');
            }
            if line.kind != LineKind::Added {
                assert_eq!(old[old_at], whole);
                old_at += 1;
                assert_eq!(line.old, Some(number(old_at)));
            }
            if line.kind != LineKind::Removed {
                new.extend(whole);
                new_at += 1;
                assert_eq!(line.new, Some(number(new_at)));
            }
        }
    }
    new.extend(old[old_at..].concat());
    new
}

/// The most lines both texts hold in the same order, the slow way.
fn shared(old: &[&[u8]], new: &[&[u8]]) -> usize {
    let mut row = vec![0; new.len() + 1];
    for a in old {
        let mut corner = 0;
        for (at, b) in new.iter().enumerate() {
            let above = row[at + 1];
            row[at + 1] = if a == b {
                corner + 1
            } else {
                above.max(row[at])
            };
            corner = above;
        }
    }
    row[new.len()]
}

/// A number below `below`, the same ones in every run.
fn random(seed: &mut u64, below: u64) -> usize {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    ((*seed >> 33) % below) as usize
}

/// A short text of a few kinds of lines, so that two have many in common.
fn some_text(seed: &mut u64) -> Vec<u8> {
    const LINES: [&str; 7] = ["a\n", "b\n", "c\n", "a\r\n", "\n", "\r\n", "a\rb\r\r\n"];
    let lines = random(seed, 24);
    let mut text: String = (0..lines)
        .map(|_| LINES[random(seed, LINES.len() as u64)])
        .collect();
    if random(seed, 4) == 0 {
        text.pop();
    }
    text.into_bytes()
}

/// The new text made of the old one and of nothing but what a card gets, read
/// as the owner reads it: a line without its break has no Windows break either.
fn rebuilt(old: &[u8], diff: Diff) -> Vec<u8> {
    let after = Form::of(b"");
    let card = serde_json::to_value(CardLines {
        added: diff.added,
        removed: diff.removed,
        before: None,
        after,
        kept: Default::default(),
        starts_programs: false,
        hunks: diff.hunks,
    });
    let old = lines_of(old);
    let (mut new, mut old_at) = (Vec::new(), 0);
    for hunk in card.unwrap()["hunks"].as_array().unwrap() {
        let count = |name: &str| hunk[name].as_u64().unwrap() as usize;
        let from = count("old_start") - usize::from(count("old_lines") > 0);
        new.extend(old[old_at..from].concat());
        old_at = from;
        for line in hunk["lines"].as_array().unwrap() {
            old_at += usize::from(line["kind"] != "added");
            if line["kind"] == "removed" {
                continue;
            }
            new.extend(line["text"].as_str().unwrap().as_bytes());
            let is_set = |name: &str| line[name].as_bool().unwrap();
            new.extend(match (is_set("no_newline"), is_set("windows_ending")) {
                (true, _) => "".as_bytes(),
                (false, true) => b"\r\n",
                (false, false) => b"\n",
            });
        }
    }
    new.extend(old[old_at..].concat());
    new
}

#[test]
fn what_a_card_gets_is_enough_to_make_the_new_text() {
    let ends = [
        "",
        "a",
        "a\n",
        "a\r",
        "a\r\n",
        "a\r\r\n",
        "\r",
        "\n",
        "\r\n",
        "a\nb\r\n",
        "a\r\nb\r",
        "a\r\nb",
        "\u{feff}a\r\n",
    ];
    let mut pairs: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    for old in ends {
        pairs.extend(ends.map(|new| (old.into(), new.into())));
    }
    let mut seed = 1;
    pairs.extend((0..3000).map(|_| (some_text(&mut seed), some_text(&mut seed))));
    for (old, new) in pairs {
        let found = diff(&old, &new, NO_LIMIT).unwrap();
        let shown = (String::from_utf8_lossy(&old), String::from_utf8_lossy(&new));
        assert_eq!(rebuilt(&old, found), new, "{shown:?}");
    }
}

#[test]
fn every_diff_leads_to_the_new_text_with_the_fewest_lines() {
    let mut seed = 1;
    for _ in 0..3000 {
        let (old, new) = (some_text(&mut seed), some_text(&mut seed));
        let found = diff(&old, &new, NO_LIMIT).unwrap();
        let shown = (String::from_utf8_lossy(&old), String::from_utf8_lossy(&new));
        assert_eq!(applied(&old, &found), new, "{shown:?}");
        let (old, new) = (lines_of(&old), lines_of(&new));
        let kept = shared(&old, &new);
        assert_eq!(found.removed, old.len() - kept, "{shown:?}");
        assert_eq!(found.added, new.len() - kept, "{shown:?}");
    }
}
