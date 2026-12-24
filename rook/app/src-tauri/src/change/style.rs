//! What an engine tends to drop of a file's form, put back before the diff, so
//! that the card and a later write share one set of bytes.

use serde::Serialize;

use super::{Ending, Form};

/// What Rook kept of the file's form that the new text had left out. A card
/// says each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Kept {
    /// The file's Windows line breaks.
    pub windows_endings: bool,
}

/// The bytes to show and, after a yes, to write: those `sent`, in the style of
/// the file that is there. `before` is None for a new file.
pub fn in_the_files_style(before: Option<Form>, sent: &[u8]) -> (Vec<u8>, Kept) {
    let mut kept = Kept::default();
    let mut bytes = sent.to_vec();
    if left_out_windows_endings(before, sent) {
        bytes = with_windows_endings(sent);
        kept.windows_endings = true;
    }
    (bytes, kept)
}

/// Whether every line break of the file is CRLF, and the new text has line
/// breaks but no CRLF. A file or text with both kinds has no one style to keep
/// or to add.
fn left_out_windows_endings(before: Option<Form>, sent: &[u8]) -> bool {
    before.is_some_and(|old| old.ending == Ending::Windows) && Form::of(sent).ending == Ending::Unix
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
