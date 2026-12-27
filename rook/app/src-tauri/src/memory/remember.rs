//! Which of the owner's messages ask Rook to remember something (#211), and
//! what. Only for words the owner sends; see docs/rook-memory.md.

/// The ways such a message begins, with the note after them. English only.
const REQUESTS: [&str; 2] = ["remember that ", "remember:"];
/// What may stand before them, in this order.
const BEFORE: [&str; 2] = ["rook,", "please "];
const LINE_BREAKS: [char; 5] = ['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}'];

/// What `message` asks Rook to remember: nothing unless it is plainly asked.
pub fn asked(message: &str) -> Option<&str> {
    let line = message.trim_start().split(LINE_BREAKS).next()?;
    let line = BEFORE.iter().fold(line, |line, word| {
        after(line, word).map_or(line, str::trim_start)
    });
    let rest = REQUESTS.iter().find_map(|request| after(line, request))?;
    let sentence = first_sentence(rest.trim());
    // A question anywhere in it is talk.
    if sentence.contains('?') {
        return None;
    }
    let note = sentence.trim_end_matches(['.', '!']).trim_end();
    (!note.is_empty()).then_some(note)
}

/// What follows `opening`, in whatever case, if `text` begins with it.
fn after<'a>(text: &'a str, opening: &str) -> Option<&'a str> {
    let head = text.get(..opening.len())?;
    head.eq_ignore_ascii_case(opening)
        .then(|| &text[opening.len()..])
}

/// Up to the first `.`, `!` or `?` that ends the text or stands before a space
/// and a capital letter, so that "e.g. this" stays whole.
fn first_sentence(text: &str) -> &str {
    let ends_at = |end: &usize| {
        let rest = &text[*end..];
        let next = rest.trim_start();
        rest.is_empty() || (next.len() < rest.len() && next.starts_with(char::is_uppercase))
    };
    let mut ends = text.match_indices(['.', '!', '?']).map(|(at, _)| at + 1);
    ends.find(ends_at).map_or(text, |end| &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_request_gives_what_follows_it() {
        for (message, note) in [
            ("Remember that I use pnpm", "I use pnpm"),
            ("remember: port 8000", "port 8000"),
            ("REMEMBER:port 8000.", "port 8000"),
            ("please remember that I use tabs!", "I use tabs"),
            ("Rook, remember that the API is v2", "the API is v2"),
            ("Rook, please remember:  spaced  ", "spaced"),
            ("  \n\nremember that after blank lines", "after blank lines"),
        ] {
            assert_eq!(asked(message), Some(note), "{message:?}");
        }
    }

    #[test]
    fn talk_and_questions_save_nothing() {
        for message in [
            "",
            "Do you remember that I use pnpm?",
            "remember when we fixed it",
            "remember to run the tests",
            "Remember I told you about it",
            "please remember",
            "I remember that it worked",
            "Can you remember: this",
            "rememberthat it is",
            "remember that",
            "remember that ",
            "remember: .",
            "remember:\nsecond line",
            "Remember that bug?",
            "remember that one? can you check it",
            "remember: is it port 8000? Tell me",
            "Fix this.\nremember that I use pnpm",
            "> remember that I was quoted",
            "rémember that",
            "ré",
        ] {
            assert_eq!(asked(message), None, "{message:?}");
        }
    }

    #[test]
    fn only_the_first_sentence_of_the_first_line_counts() {
        for (message, note) in [
            ("remember that I use pnpm. Now add lodash?", "I use pnpm"),
            ("remember that I use pnpm! Go.", "I use pnpm"),
            (
                "remember that tools, e.g. pnpm, are fine",
                "tools, e.g. pnpm, are fine",
            ),
            ("remember that the file is a.B", "the file is a.B"),
            ("remember: port 8000\nand this is pasted", "port 8000"),
            ("remember: port 8000\r\nmore", "port 8000"),
            ("remember: one\u{2028}two", "one"),
        ] {
            assert_eq!(asked(message), Some(note), "{message:?}");
        }
    }
}
