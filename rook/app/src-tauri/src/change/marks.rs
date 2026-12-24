//! What a change card boxes or draws on its own in a line, counted so that the window
//! never gets more than it can draw. A test keeps these lists equal to judged.ts's.

use crate::policy::is_unseen;

/// Spaces other than the ordinary one, and what is drawn as nothing or as a
/// space. U+FE0F counts even after an emoji, where the window doesn't mark it.
const LOOKALIKE: [(char, char); 10] = [
    ('\u{a0}', '\u{a0}'),
    ('\u{1680}', '\u{1680}'),
    ('\u{17b4}', '\u{17b5}'),
    ('\u{2000}', '\u{200a}'),
    ('\u{202f}', '\u{202f}'),
    ('\u{205f}', '\u{205f}'),
    ('\u{2800}', '\u{2800}'),
    ('\u{3000}', '\u{3000}'),
    ('\u{fe0f}', '\u{fe0f}'),
    ('\u{fff0}', '\u{fffb}'),
];

/// Latin letters.
const LATIN: [(char, char); 12] = [
    ('\u{41}', '\u{5a}'),
    ('\u{61}', '\u{7a}'),
    ('\u{aa}', '\u{aa}'),
    ('\u{ba}', '\u{ba}'),
    ('\u{c0}', '\u{d6}'),
    ('\u{d8}', '\u{f6}'),
    ('\u{f8}', '\u{2af}'),
    ('\u{1d00}', '\u{1d7f}'),
    ('\u{1e00}', '\u{1eff}'),
    ('\u{2c60}', '\u{2c7f}'),
    ('\u{a720}', '\u{a7ff}'),
    ('\u{ab30}', '\u{ab6f}'),
];

/// The alphabets with letters that pass for Latin ones: Greek, Coptic,
/// Cyrillic, Armenian, Cherokee and Lisu.
const OTHER_ALPHABETS: [(char, char); 12] = [
    ('\u{370}', '\u{3ff}'),
    ('\u{400}', '\u{52f}'),
    ('\u{531}', '\u{58a}'),
    ('\u{13a0}', '\u{13ff}'),
    ('\u{1c80}', '\u{1c8f}'),
    ('\u{1f00}', '\u{1fff}'),
    ('\u{2c80}', '\u{2cff}'),
    ('\u{2de0}', '\u{2dff}'),
    ('\u{a4d0}', '\u{a4ff}'),
    ('\u{a640}', '\u{a69f}'),
    ('\u{ab70}', '\u{abbf}'),
    ('\u{1e030}', '\u{1e08f}'),
];

/// Full-width and mathematical letters, which pass for plain ones wherever they
/// stand.
const WIDE_AND_MATH: [(char, char); 14] = [
    ('\u{2102}', '\u{2102}'),
    ('\u{210a}', '\u{2113}'),
    ('\u{2115}', '\u{2115}'),
    ('\u{2119}', '\u{211d}'),
    ('\u{2124}', '\u{2124}'),
    ('\u{2128}', '\u{2128}'),
    ('\u{212a}', '\u{212d}'),
    ('\u{212f}', '\u{2131}'),
    ('\u{2133}', '\u{2134}'),
    ('\u{213c}', '\u{213f}'),
    ('\u{2145}', '\u{2149}'),
    ('\u{ff21}', '\u{ff3a}'),
    ('\u{ff41}', '\u{ff5a}'),
    ('\u{1d400}', '\u{1d7ff}'),
];

/// Full-width digits, which pass for plain ones too. Unlike the letters, they
/// don't make a word Latin.
const WIDE_DIGITS: [(char, char); 1] = [('\u{ff10}', '\u{ff19}')];

/// What holds a word together besides its letters and what can't be seen:
/// digits, `_`, marks on letters and what is drawn as nothing.
const WORD_JOINERS: [(char, char); 10] = [
    ('\u{30}', '\u{39}'),
    ('\u{5f}', '\u{5f}'),
    ('\u{300}', '\u{36f}'),
    ('\u{17b4}', '\u{17b5}'),
    ('\u{1ab0}', '\u{1aff}'),
    ('\u{1dc0}', '\u{1dff}'),
    ('\u{20d0}', '\u{20ff}'),
    ('\u{fe0f}', '\u{fe0f}'),
    ('\u{fe20}', '\u{fe2f}'),
    ('\u{fff0}', '\u{fffb}'),
];

/// The blocks Unicode keeps for letters written from right to left.
const RIGHT_TO_LEFT: [(char, char); 5] = [
    ('\u{590}', '\u{8ff}'),
    ('\u{fb1d}', '\u{fdff}'),
    ('\u{fe70}', '\u{fefc}'),
    ('\u{10800}', '\u{10fff}'),
    ('\u{1e800}', '\u{1efff}'),
];

/// What one or more lines have the window draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    /// Characters it writes out in a box.
    pub boxed: usize,
    /// Runs of tabs and of right-to-left letters, each drawn on its own.
    pub apart: usize,
}

impl std::ops::Add for Marks {
    type Output = Marks;

    fn add(self, more: Marks) -> Marks {
        Marks {
            boxed: self.boxed + more.boxed,
            apart: self.apart + more.apart,
        }
    }
}

impl Marks {
    /// Of a line without its line break.
    pub fn of(line: &str) -> Marks {
        let boxed = line.chars().filter(|&c| is_boxed_alone(c)).count();
        let tabs = runs(line, |c| c == '\t');
        // A box in the middle parts a run of right-to-left letters.
        let right_to_left = runs(line, |c| is_in(&RIGHT_TO_LEFT, c) && !is_boxed_alone(c));
        Marks {
            boxed: boxed + lookalike_letters(line),
            apart: tabs + right_to_left,
        }
    }
}

fn is_in(list: &[(char, char)], c: char) -> bool {
    list.iter().any(|(a, b)| (*a..=*b).contains(&c))
}

/// Whether `c` gets a box whatever stands around it. A tab is drawn, not boxed.
fn is_boxed_alone(c: char) -> bool {
    c != '\t' && (is_unseen(c) || is_in(&LOOKALIKE, c))
}

/// How many runs of characters that are `wanted` the line has.
fn runs(line: &str, wanted: impl Fn(char) -> bool) -> usize {
    let mut in_a_run = false;
    line.chars()
        .filter(|&c| {
            let starts = wanted(c) && !in_a_run;
            in_a_run = wanted(c);
            starts
        })
        .count()
}

/// Whether `c` can be part of a word, so that it doesn't end one.
fn is_of_a_word(c: char) -> bool {
    let lists: [&[(char, char)]; 5] = [
        &LATIN,
        &OTHER_ALPHABETS,
        &WIDE_AND_MATH,
        &WIDE_DIGITS,
        &WORD_JOINERS,
    ];
    let is_hidden = c != '\t' && is_unseen(c);
    is_hidden || lists.iter().any(|list| is_in(list, c))
}

/// Letters that pass for others: full-width and mathematical ones and full-width
/// digits, and those of another alphabet in a word that has Latin ones too.
fn lookalike_letters(line: &str) -> usize {
    let mut after_backslash = false;
    let mut count = 0;
    // Each piece is a word, which may be empty, and the character that ends it.
    for piece in line.split_inclusive(|c| !is_of_a_word(c)) {
        let word = piece.trim_end_matches(|c| !is_of_a_word(c));
        count += lookalikes_in(word, after_backslash);
        after_backslash = piece.ends_with('\\');
    }
    count
}

fn lookalikes_in(word: &str, after_backslash: bool) -> usize {
    // In code, the letter of `\n`, `\r` and `\t` belongs to the escape, not to
    // the word that follows.
    let escaped = word.strip_prefix(['n', 'r', 't']);
    let own = escaped.filter(|_| after_backslash).unwrap_or(word);
    let has_latin = own
        .chars()
        .any(|c| is_in(&LATIN, c) || is_in(&WIDE_AND_MATH, c));
    let passes_for_another = |c: char| {
        is_in(&WIDE_AND_MATH, c)
            || is_in(&WIDE_DIGITS, c)
            || has_latin && is_in(&OTHER_ALPHABETS, c)
    };
    word.chars().filter(|&c| passes_for_another(c)).count()
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    /// A line, the letters in it that pass for others, the runs drawn on their
    /// own, and why. The window's test reads the same file.
    #[derive(Deserialize)]
    struct Case {
        line: String,
        letters: String,
        apart: usize,
        why: String,
    }

    #[test]
    fn a_line_is_counted_as_the_window_draws_it() {
        let cases: Vec<Case> = serde_json::from_str(include_str!("marks_cases.json")).unwrap();
        assert!(cases.len() > 20);
        for case in cases {
            let Case {
                line,
                letters,
                apart,
                why,
            } = case;
            assert_eq!(
                lookalike_letters(&line),
                letters.chars().count(),
                "{why}: {line:?}"
            );
            assert_eq!(Marks::of(&line).apart, apart, "{why}: {line:?}");
        }
    }

    #[test]
    fn boxes_and_runs_of_lines_add_up() {
        let line = Marks::of("a\u{200b}\u{a0}\tb \u{430}c \u{5d0}");
        assert_eq!(line, Marks { boxed: 3, apart: 2 });
        assert_eq!(line + line, Marks { boxed: 6, apart: 4 });
    }
}
