//! The change an engine asks for, as Rook sees it: its own read of the file,
//! the bytes a yes would write, and its own diff of the two. Nothing here writes:
//! that is `writer`.

mod diff;
mod marks;
mod place;
mod style;
#[cfg(test)]
pub mod testing;

use std::fmt;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde::Serialize;
use sha2::{Digest, Sha256};

pub use diff::Diff;
pub(crate) use diff::{TooMuch, diff as diff_lines};
use marks::Marks;
pub(crate) use place::why_impossible_in;
pub use style::Kept;

use crate::policy::{ASK_AGAIN, Action, Approval, Refusal, START_MARK, Target, starts_programs};
use crate::replacer::identity;

/// The largest text, old or new, that Rook shows a change of.
pub const SIZE_LIMIT: usize = 1 << 20;
/// The most lines a change may add and remove together.
pub const LINE_LIMIT: usize = 2000;
/// The most characters that can't be seen, or look like others, in the lines of
/// a change. The window boxes each, and 100,000 boxes kept it busy for two
/// seconds.
pub const UNSEEN_LIMIT: usize = 10_000;
/// The most runs of tabs and of right-to-left letters in the lines of a change.
/// The window draws each on its own: 50,000 kept it busy for 1.6 seconds, in
/// which nothing could be refused or stopped, and 25,000 for under a second.
pub const APART_LIMIT: usize = 30_000;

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
    pub(crate) fn of(text: &[u8]) -> Form {
        let (mut windows, mut unix) = (false, false);
        let lines = text.split_inclusive(|&byte| byte == b'\n');
        for line in lines.filter_map(|line| line.strip_suffix(b"\n")) {
            match line.ends_with(b"\r") {
                true => windows = true,
                false => unix = true,
            }
        }
        Form {
            bom: text.starts_with(START_MARK),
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
#[derive(Clone)]
pub struct Before {
    /// SHA-256 of its bytes, to know at a yes that it is unchanged.
    pub hash: [u8; 32],
    /// How many bytes it has.
    pub size: u64,
    /// Its permission bits.
    pub mode: u32,
    pub form: Form,
    /// Which file was read, whatever its name leads to later.
    pub file: (u64, u64),
}

/// What the card of a change has to show of it.
#[derive(Debug)]
pub enum Change {
    /// Its lines, from Rook's own diff.
    Shown(Box<Proposal>),
    /// No lines, and why. It holds nothing that could be written.
    Unshown(Unshown),
}

/// Why a card shows no lines of a change, for the owner: the model is not told,
/// since it can depend on what the file holds.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct Unshown {
    pub why_unshown: String,
    /// The reason is that Rook can't make the change.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_impossible: bool,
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
    /// The bytes a yes would write: those asked for, in the file's style.
    pub after: Vec<u8>,
    /// What of the file's style the text asked for had left out.
    pub kept: Kept,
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
/// rules may be the reason for one, never what the file holds. `home` is the
/// home folder.
pub fn of(approval: &Approval, home: &Path) -> Result<Option<Change>, Refusal> {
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
            return Ok(Some(Change::Unshown(Unshown {
                why_unshown: why,
                is_impossible: false,
            })));
        }
    };
    // Where each read asks, the owner gets a card that says so instead.
    if proposal.changes_nothing() && approval.reads_unasked() {
        let kept = match proposal.kept.named() {
            Some(kept) => format!(" with the file's {kept}, which Rook keeps"),
            None => String::new(),
        };
        return Err(Refusal::new(format!(
            "{written:?} already holds exactly this text{kept}, so there is nothing to change."
        )));
    }
    // Last, so that it changes no answer given at once: only what a card says.
    let read = proposal.before.as_ref().map(|before| before.file);
    Ok(Some(
        match place::why_impossible(approval.folder(), below, read, home) {
            Some(why) => Change::Unshown(Unshown {
                why_unshown: why,
                is_impossible: true,
            }),
            None => Change::Shown(Box::new(proposal)),
        },
    ))
}

impl Proposal {
    /// Whether the file is there and already holds exactly the new bytes.
    fn changes_nothing(&self) -> bool {
        self.before.is_some() && self.diff.hunks.is_empty()
    }
}

/// The change of the judged file to the `sent` text, if Rook can show it whole.
/// `below` is the file's path in the chat's folder.
fn proposal(
    target: &Target,
    written: &str,
    below: &Path,
    sent: &[u8],
) -> Result<Proposal, CantShow> {
    let (old, before) = read(target, written)?;
    let form_before = before.as_ref().map(|before| before.form);
    let (after, kept) = style::in_the_files_style(form_before, sent);
    // `sent` is within the limit: only what Rook kept can have taken it over.
    if after.len() > SIZE_LIMIT {
        return Err(too_large_as_kept(written, kept));
    }
    let diff = diff::diff(&old, &after, LINE_LIMIT).map_err(|why| not_compared(why, written))?;
    let marks = marks_of(&diff);
    if marks.boxed > UNSEEN_LIMIT {
        return Err(too_many_unseen(written));
    }
    if marks.apart > APART_LIMIT {
        return Err(too_many_apart(written));
    }
    let mode = before.as_ref().map_or(0, |before| before.mode);
    Ok(Proposal {
        before,
        form: Form::of(&after),
        diff,
        starts_programs: starts_programs(below, mode, [&old, &after]),
        after,
        kept,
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

/// What the shown lines have the card draw. The `\r` of a Windows line ending
/// is no part of that: the card says it in words.
fn marks_of(diff: &Diff) -> Marks {
    let lines = diff.hunks.iter().flat_map(|hunk| &hunk.lines);
    lines
        .map(|line| {
            let bytes = line.before_windows_ending().unwrap_or(&line.bytes);
            Marks::of(&String::from_utf8_lossy(bytes))
        })
        .fold(Marks::default(), |all, line| all + line)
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
         or only look like others, more than Rook can mark.",
        grouped(UNSEEN_LIMIT)
    );
    CantShow {
        why,
        advice: CHANGE_LESS,
    }
}

fn too_many_apart(written: &str) -> CantShow {
    let why = format!(
        "the lines of this change to {written:?} hold more than {} separate groups of tabs or of \
         right-to-left letters, more than Rook can draw without freezing.",
        grouped(APART_LIMIT)
    );
    CantShow {
        why,
        advice: CHANGE_LESS,
    }
}

/// The text asked for fits, but not with what Rook keeps of the file's style.
fn too_large_as_kept(written: &str, kept: Kept) -> CantShow {
    let why = format!(
        "with the file's {}, the new text of {written:?} is over {}, more than Rook can show.",
        kept.named().unwrap_or_default(),
        most_text()
    );
    CantShow {
        why,
        advice: " Keep the file smaller, or ask the owner to make this change by hand.",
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
        size: bytes.len() as u64,
        mode: meta.permissions().mode() & 0o7777,
        form: Form::of(&bytes),
        file: identity(&meta),
    };
    Ok((bytes, Some(before)))
}

#[cfg(test)]
mod tests;
