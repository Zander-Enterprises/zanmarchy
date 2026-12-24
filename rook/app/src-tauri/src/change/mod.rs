//! The change an engine asks for, as Rook sees it: its own read of the file,
//! the bytes asked for, and its own diff of the two. Nothing here writes.

mod diff;
#[cfg(test)]
pub mod testing;

use std::fmt;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde::Serialize;
use sha2::{Digest, Sha256};

pub use diff::Diff;
use diff::TooMuch;

use crate::policy::{ASK_AGAIN, Action, Approval, Refusal, Target, is_unseen, starts_programs};

/// The largest text, old or new, that Rook shows a change of.
pub const SIZE_LIMIT: usize = 1 << 20;
/// The most lines a change may add and remove together.
pub const LINE_LIMIT: usize = 2000;
/// The most characters that can't be seen in the lines of a change. The window
/// marks each, and 100,000 marks kept it busy for two seconds.
pub const UNSEEN_LIMIT: usize = 10_000;
/// Spaces other than the ordinary one, and what is drawn as nothing or as a
/// space, which the window marks too. The same as LOOKALIKE in
/// src/lib/chat/judged.ts, where a test compares them. U+FE0F counts even after
/// an emoji, where the window doesn't mark it.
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

/// How the lines of a text end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ending {
    /// It has no line break.
    None,
    Unix,
    Windows,
    Mixed,
}

/// What a text's lines don't show about how it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Form {
    /// It starts with a byte-order mark.
    pub bom: bool,
    pub ending: Ending,
    /// None for an empty text, which has no last line.
    pub final_newline: Option<bool>,
}

impl Form {
    fn of(text: &[u8]) -> Form {
        let (mut windows, mut unix) = (false, false);
        let lines = text.split_inclusive(|&byte| byte == b'\n');
        for line in lines.filter_map(|line| line.strip_suffix(b"\n")) {
            match line.ends_with(b"\r") {
                true => windows = true,
                false => unix = true,
            }
        }
        Form {
            bom: text.starts_with(b"\xef\xbb\xbf"),
            ending: match (windows, unix) {
                (false, false) => Ending::None,
                (true, false) => Ending::Windows,
                (false, true) => Ending::Unix,
                (true, true) => Ending::Mixed,
            },
            final_newline: (!text.is_empty()).then(|| text.ends_with(b"\n")),
        }
    }
}

/// The file that is there, as Rook read it for the card.
pub struct Before {
    /// SHA-256 of its bytes, to know at a yes that it is unchanged.
    pub hash: [u8; 32],
    /// Its permission bits.
    pub mode: u32,
    pub form: Form,
}

/// What the card of a change has to show of it.
#[derive(Debug)]
pub enum Change {
    /// Its lines, from Rook's own diff.
    Shown(Box<Proposal>),
    /// No lines, and why. It holds nothing that could be written.
    Unshown(Unshown),
}

/// Why Rook can't show the lines of a change, for the owner: the model is not
/// told, since it can depend on what the file holds.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct Unshown {
    pub why_unshown: String,
}

/// Without the file's name.
impl fmt::Debug for Unshown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Unshown(private)")
    }
}

/// A change that waits for the owner. Which file it is, by identity too, is
/// held by the approval it belongs to.
pub struct Proposal {
    /// None if the file would be created.
    pub before: Option<Before>,
    /// The bytes asked for, exactly.
    pub after: Vec<u8>,
    pub form: Form,
    pub diff: Diff,
    /// Whether the file can start programs later, as far as Rook can tell.
    pub starts_programs: bool,
}

/// Without the file's text.
impl fmt::Debug for Proposal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Proposal(private)")
    }
}

/// What the card of `approval` shows of the change it asks for, as Rook reads
/// the file now, or None if it is no change. A refusal gets no card and goes to
/// the model at once. Where each read asks, only the call itself and Rook's
/// rules may be the reason for one, never what the file holds.
pub fn of(approval: &Approval) -> Result<Option<Change>, Refusal> {
    if approval.call.action != Action::Write {
        return Ok(None);
    }
    let ([target], [written]) = (approval.targets.as_slice(), approval.call.paths()) else {
        return Err(Refusal::new(
            "Rook takes one file in each change. Change the files one at a time.".into(),
        ));
    };
    let content = approval.call.content().ok_or_else(|| {
        Refusal::new("the call lacks the whole new text of the file, so Rook can't show it.".into())
    })?;
    let after = new_text(content, written)?;

    // From here on the answer can depend on what the file holds.
    let below = target.path.strip_prefix(approval.folder());
    let below = below.unwrap_or(&target.path);
    let proposal = match proposal(target, written, below, after) {
        Ok(proposal) => proposal,
        // This chat may read the file without a card anyway.
        Err(cant) if approval.reads_unasked() => return Err(cant.told()),
        Err(CantShow { why, .. }) => {
            return Ok(Some(Change::Unshown(Unshown { why_unshown: why })));
        }
    };
    // Where each read asks, the owner gets a card that says so instead.
    if proposal.changes_nothing() && approval.reads_unasked() {
        return Err(Refusal::new(format!(
            "{written:?} already holds exactly this text, so there is nothing to change."
        )));
    }
    Ok(Some(Change::Shown(Box::new(proposal))))
}

impl Proposal {
    /// Whether the file is there and already holds exactly the new bytes.
    fn changes_nothing(&self) -> bool {
        self.before.is_some() && self.diff.hunks.is_empty()
    }
}

/// The change of the judged file to `after`, if Rook can show it whole. `below`
/// is the file's path in the chat's folder.
fn proposal(
    target: &Target,
    written: &str,
    below: &Path,
    after: &[u8],
) -> Result<Proposal, CantShow> {
    let (old, before) = read(target, written)?;
    let diff = diff::diff(&old, after, LINE_LIMIT).map_err(|why| not_compared(why, written))?;
    if unseen(&diff) > UNSEEN_LIMIT {
        return Err(too_many_unseen(written));
    }
    let mode = before.as_ref().map_or(0, |before| before.mode);
    Ok(Proposal {
        before,
        after: after.to_vec(),
        form: Form::of(after),
        diff,
        starts_programs: starts_programs(below, mode, [&old, after]),
    })
}

/// What a model can do about a change that is too much to show.
const CHANGE_LESS: &str = " Change less at a time, or ask the owner to make this change by hand.";

/// Why Rook can't show a change it looked at: what is so, which a card says
/// too, and what only a model is told to do about it.
struct CantShow {
    why: String,
    advice: &'static str,
}

impl CantShow {
    fn told(self) -> Refusal {
        Refusal::new(self.why + self.advice)
    }
}

/// A file that can't be opened or read. What to do about it is left off a card.
impl From<Refusal> for CantShow {
    fn from(refusal: Refusal) -> CantShow {
        let said = refusal.to_string();
        let (why, advice) = match said.strip_suffix(ASK_AGAIN) {
            Some(why) => (why.to_string(), ASK_AGAIN),
            None => (format!("{said}."), ""),
        };
        CantShow { why, advice }
    }
}

/// How many characters of the shown lines the card writes out and marks: not a
/// tab, nor the `\r` of a Windows line ending, which it says in words.
fn unseen(diff: &Diff) -> usize {
    let lines = diff.hunks.iter().flat_map(|hunk| &hunk.lines);
    lines
        .map(|line| {
            let bytes = line.before_windows_ending().unwrap_or(&line.bytes);
            let text = String::from_utf8_lossy(bytes);
            text.chars().filter(|&c| is_marked(c)).count()
        })
        .sum()
}

/// Whether the card marks `c` in a line. Blanks at a line's end are one mark.
fn is_marked(c: char) -> bool {
    let is_lookalike = LOOKALIKE.iter().any(|(a, b)| (*a..=*b).contains(&c));
    c != '\t' && (is_unseen(c) || is_lookalike)
}

/// Why the old and new text of `written` weren't compared to the end.
fn not_compared(why: TooMuch, written: &str) -> CantShow {
    let why = match why {
        TooMuch::Lines => format!(
            "this would add and remove more than {} lines of {written:?}, more than Rook can show.",
            grouped(LINE_LIMIT)
        ),
        TooMuch::Work => format!(
            "comparing the old and new text of {written:?} takes too long, as when thousands of \
             its lines are alike."
        ),
    };
    CantShow {
        why,
        advice: CHANGE_LESS,
    }
}

fn too_many_unseen(written: &str) -> CantShow {
    let why = format!(
        "the lines of this change to {written:?} hold more than {} characters that can't be seen \
         or only look like a space, more than Rook can mark.",
        grouped(UNSEEN_LIMIT)
    );
    CantShow {
        why,
        advice: CHANGE_LESS,
    }
}

/// A count as a sentence writes it, such as "2,000".
fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (at, digit) in digits.char_indices() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// `SIZE_LIMIT` as a sentence writes it.
fn most_text() -> String {
    format!("{} MiB", SIZE_LIMIT >> 20)
}

/// The bytes asked for, unless Rook couldn't show them. `written` names the
/// file as the engine did.
fn new_text<'a>(content: &'a str, written: &str) -> Result<&'a [u8], Refusal> {
    if content.len() > SIZE_LIMIT {
        return Err(Refusal::new(format!(
            "the new text of {written:?} is over {}, more than Rook can show. Keep the file \
             smaller, or ask the owner to make this change by hand.",
            most_text()
        )));
    }
    if content.contains('\0') {
        return Err(Refusal::new(format!(
            "the new text of {written:?} holds a NUL byte, so it is not plain text. Send plain \
             text."
        )));
    }
    Ok(content.as_bytes())
}

/// The bytes of the judged file and what to keep of it; nothing for a file that
/// isn't there.
fn read(target: &Target, written: &str) -> Result<(Vec<u8>, Option<Before>), CantShow> {
    let Some(file) = target.open()? else {
        return Ok((Vec::new(), None));
    };
    let unreadable = |error| Refusal::new(format!("Rook can't read {written:?}: {error}"));
    let meta = file.metadata().map_err(unreadable)?;
    let mut bytes = Vec::new();
    // One byte more than the limit shows that it passed it.
    let most = SIZE_LIMIT as u64 + 1;
    file.take(most)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() > SIZE_LIMIT {
        let why = format!(
            "{written:?} is over {}, more than Rook can show a change of.",
            most_text()
        );
        let advice = " Ask the owner to change it by hand.";
        return Err(CantShow { why, advice });
    }
    if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
        let why =
            format!("{written:?} is not a UTF-8 text file, so Rook can't show a change to it.");
        let advice = " Leave it as it is, or ask the owner to change it by hand.";
        return Err(CantShow { why, advice });
    }
    let before = Before {
        hash: Sha256::digest(&bytes).into(),
        mode: meta.permissions().mode() & 0o7777,
        form: Form::of(&bytes),
    };
    Ok((bytes, Some(before)))
}

#[cfg(test)]
mod tests;
