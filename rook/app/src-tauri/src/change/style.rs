//! What an engine tends to drop of a file's form, put back before the diff, so
//! that the card and a later write share one set of bytes.

use serde::Serialize;

use super::{Ending, Form};
use crate::policy::START_MARK;

/// What Rook kept of the file's form that the new text had left out. A card
/// says each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Kept {
    /// The file's Windows line breaks.
    pub windows_endings: bool,
    /// The byte-order mark at the file's start.
    pub start_mark: bool,
}

impl Kept {
    /// What was kept, as a sentence names it after "the file's".
    pub fn named(self) -> Option<&'static str> {
        match (self.windows_endings, self.start_mark) {
            (false, false) => None,
            (true, false) => Some("Windows line breaks"),
            (false, true) => Some("invisible start mark"),
            (true, true) => Some("Windows line breaks and invisible start mark"),
        }
    }
}

/// The bytes to show and, after a yes, to write: those `sent`, in the style of
/// the file that is there. `before` is None for a new file.
pub fn in_the_files_style(before: Option<Form>, sent: &[u8]) -> (Vec<u8>, Kept) {
    // Each is decided by the text as sent, so neither depends on the other.
    let kept = Kept {
        windows_endings: left_out_windows_endings(before, sent),
        start_mark: left_out_start_mark(before, sent),
    };
    let mut bytes = match kept.windows_endings {
        true => with_windows_endings(sent),
        false => sent.to_vec(),
    };
    if kept.start_mark {
        bytes.splice(0..0, START_MARK.iter().copied());
    }
    (bytes, kept)
}

/// Whether every line break of the file is CRLF, and the new text has line
/// breaks but no CRLF. A file or text with both kinds has no one style to keep
/// or to add.
fn left_out_windows_endings(before: Option<Form>, sent: &[u8]) -> bool {
    before.is_some_and(|old| old.ending == Ending::Windows) && Form::of(sent).ending == Ending::Unix
}

/// Whether the file starts with a byte-order mark and the new text doesn't. An
/// empty text stays empty, as there is nothing left for a mark to describe.
fn left_out_start_mark(before: Option<Form>, sent: &[u8]) -> bool {
    before.is_some_and(|old| old.bom) && !sent.is_empty() && !sent.starts_with(START_MARK)
}

/// `text`, which holds no CRLF, with a `\r` before each line break. No line
/// break is added or removed, also not at the end.
fn with_windows_endings(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for &byte in text {
        if byte == b'\n' {
            out.push(b'\r');
        }
        out.push(byte);
    }
    out
}
