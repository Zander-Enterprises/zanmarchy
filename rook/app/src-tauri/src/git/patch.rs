//! The lines of a diff: Git's patch of one file read into hunks, and the raw
//! lines of a file Git has no other side for.

use serde::{Serialize, Serializer};

use super::read::{odd, plain};
use super::run::GitError;

/// A diff is cut off after this many lines, or this many bytes of them.
pub const LINE_LIMIT: usize = 20_000;
pub const BYTE_LIMIT: usize = 2 * 1024 * 1024;

/// Where Git looks for a NUL byte to call a file binary.
const BINARY_CHECK: usize = 8000;

/// A block of nearby changes with the lines around them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Hunk<L = Line> {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub lines: Vec<L>,
    /// Lines are missing at the end, so the counts above are not those of
    /// `lines` and no patch may be made from this hunk.
    pub cut: bool,
}

impl Hunk {
    /// The hunk with its lines as a screen gets them, their text through `show`.
    pub fn shown(&self, show: impl Fn(&str) -> String) -> Hunk<Shown> {
        Hunk {
            old_start: self.old_start,
            old_lines: self.old_lines,
            new_start: self.new_start,
            new_lines: self.new_lines,
            lines: self.lines.iter().map(|line| line.shown(&show)).collect(),
            cut: self.cut,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: LineKind,
    /// Its number in the old and in the new file.
    pub old: Option<u32>,
    pub new: Option<u32>,
    /// Without the `\n` but with a Windows `\r`. In a hunk, these are the
    /// bytes Git stores: line endings evened out and filters run, as
    /// `.gitattributes` says. In `Content::RawText`, they are the bytes on the
    /// disk, which Git may store differently: never patch with those.
    pub bytes: Vec<u8>,
    /// The file ends here, without a line break.
    pub no_newline: bool,
}

/// A line as a screen gets it.
#[derive(Serialize)]
pub struct Shown {
    kind: LineKind,
    old: Option<u32>,
    new: Option<u32>,
    text: String,
    windows_ending: bool,
    no_newline: bool,
}

impl Line {
    /// What stands before a Windows line ending, if the line has one. A `\r` is
    /// part of one only with the `\n` it comes before.
    pub fn before_windows_ending(&self) -> Option<&[u8]> {
        self.bytes.strip_suffix(b"\r").filter(|_| !self.no_newline)
    }

    fn shown(&self, show: impl Fn(&str) -> String) -> Shown {
        let without_cr = self.before_windows_ending();
        let text = String::from_utf8_lossy(without_cr.unwrap_or(&self.bytes));
        Shown {
            kind: self.kind,
            old: self.old,
            new: self.new,
            text: show(&text),
            windows_ending: without_cr.is_some(),
            no_newline: self.no_newline,
        }
    }
}

/// What the screen gets: the text made safe to show, never to patch with.
impl Serialize for Line {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.shown(|text| plain(text, true)).serialize(serializer)
    }
}

#[derive(Debug, Default)]
pub(super) struct Patch {
    pub(super) hunks: Vec<Hunk>,
    pub(super) cut: bool,
    pub(super) binary: bool,
}

/// How much of a diff may still be shown.
struct Budget {
    lines: usize,
    bytes: usize,
}

impl Budget {
    fn new() -> Budget {
        Budget {
            lines: LINE_LIMIT,
            bytes: BYTE_LIMIT,
        }
    }

    fn take(&mut self, line: &[u8]) -> bool {
        if self.lines == 0 || line.len() > self.bytes {
            return false;
        }
        self.lines -= 1;
        self.bytes -= line.len();
        true
    }
}

/// Reads Git's patch of one file. A file that became something else has two
/// parts, a removal and an addition; their hunks are listed in that order.
pub(super) fn parse_patch(raw: &[u8]) -> Result<Patch, GitError> {
    let mut patch = Patch::default();
    let mut budget = Budget::new();
    let mut lines = raw.split(|&b| b == b'\n').peekable();
    while let Some(line) = lines.next() {
        // Between hunks come only Git's own lines, with names it has quoted.
        // Inside one the counts decide, so no file content is read as either.
        patch.binary |= line.starts_with(b"Binary files ");
        if !line.starts_with(b"@@ ") {
            continue;
        }
        let mut hunk = hunk_header(line).ok_or_else(|| odd("hunk"))?;
        let (mut old, mut new) = (hunk.old_start, hunk.new_start);
        let (mut old_left, mut new_left) = (hunk.old_lines, hunk.new_lines);
        while old_left > 0 || new_left > 0 {
            let line = lines.next().ok_or_else(|| odd("hunk"))?;
            let (kind, bytes) = match line.split_first() {
                Some((b' ', rest)) => (LineKind::Context, rest),
                // `diff.suppressBlankEmpty` leaves the space out.
                None => (LineKind::Context, line),
                Some((b'+', rest)) => (LineKind::Added, rest),
                Some((b'-', rest)) => (LineKind::Removed, rest),
                Some(_) => return Err(odd("hunk")),
            };
            let in_old = kind != LineKind::Added;
            let in_new = kind != LineKind::Removed;
            let left = |count: u32, used: bool| count.checked_sub(u32::from(used));
            old_left = left(old_left, in_old).ok_or_else(|| odd("hunk"))?;
            new_left = left(new_left, in_new).ok_or_else(|| odd("hunk"))?;
            // `\ No newline at end of file`, about the line before it.
            let no_newline = lines.next_if(|next| next.starts_with(b"\\")).is_some();
            if !budget.take(bytes) {
                hunk.cut = true;
                break;
            }
            hunk.lines.push(Line {
                kind,
                old: in_old.then_some(old),
                new: in_new.then_some(new),
                bytes: bytes.to_vec(),
                no_newline,
            });
            old += u32::from(in_old);
            new += u32::from(in_new);
        }
        patch.cut = hunk.cut;
        if !hunk.lines.is_empty() {
            patch.hunks.push(hunk);
        }
        if patch.cut {
            break;
        }
    }
    Ok(patch)
}

/// `@@ -<start>[,<count>] +<start>[,<count>] @@`, then maybe a heading.
fn hunk_header(line: &[u8]) -> Option<Hunk> {
    let line = String::from_utf8_lossy(line);
    let (ranges, _) = line.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let range = |text: &str| -> Option<(u32, u32)> {
        match text.split_once(',') {
            Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
            None => Some((text.parse().ok()?, 1)),
        }
    };
    let (old_start, old_lines) = range(old)?;
    let (new_start, new_lines) = range(new)?;
    Some(Hunk {
        old_start,
        old_lines,
        new_start,
        new_lines,
        lines: Vec::new(),
        cut: false,
    })
}

/// The raw lines of a file Git has no other side for: every one is new. They
/// make no hunk, because Git may store other bytes. `true` when lines are
/// missing at the end; None for a binary file.
pub(super) fn whole_file(bytes: &[u8]) -> Option<(Vec<Line>, bool)> {
    if bytes[..bytes.len().min(BINARY_CHECK)].contains(&0) {
        return None;
    }
    let mut lines = Vec::new();
    if bytes.is_empty() {
        return Some((lines, false));
    }
    let ends_with_newline = bytes.ends_with(b"\n");
    let content = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    let mut budget = Budget::new();
    for (number, line) in (1u32..).zip(content.split(|&b| b == b'\n')) {
        if !budget.take(line) {
            return Some((lines, true));
        }
        lines.push(Line {
            kind: LineKind::Added,
            old: None,
            new: Some(number),
            bytes: line.to_vec(),
            no_newline: false,
        });
    }
    if let Some(last) = lines.last_mut() {
        last.no_newline = !ends_with_newline;
    }
    Some((lines, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_in_another_form_is_an_error() {
        for bad in [
            "@@ nonsense",
            "@@ -1 +1 @@\n-a",
            "@@ -1 +1 @@\n-a\n-b\n+c\n",
            "@@ -1 +1 @@\n?a\n",
        ] {
            assert!(parse_patch(bad.as_bytes()).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn lines_are_shown_as_plain_text() {
        let line = Line {
            kind: LineKind::Added,
            old: None,
            new: Some(1),
            bytes: b"\ta\x1b[2J\xff\xe2\x80\xae<b>".to_vec(),
            no_newline: false,
        };
        let shown = serde_json::to_value(&line).unwrap();
        assert_eq!(shown["text"], "\ta\\u{1b}[2J\u{fffd}\\u{202e}<b>");
        assert_eq!(shown["kind"], "added");
    }

    #[test]
    fn a_carriage_return_is_a_windows_ending_only_before_a_line_break() {
        for (no_newline, text, windows_ending) in [(false, "a", true), (true, "a\\r", false)] {
            let line = Line {
                kind: LineKind::Added,
                old: None,
                new: Some(1),
                bytes: b"a\r".to_vec(),
                no_newline,
            };
            let shown = serde_json::to_value(&line).unwrap();
            assert_eq!(shown["text"], text);
            assert_eq!(shown["windows_ending"], windows_ending);
        }
    }
}
