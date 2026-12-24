//! Rook's own line diff, so that a card shows the very bytes a yes would write:
//! Git would show what it stores, as a folder's own settings have it.

use std::collections::HashMap;
use std::ops::Range;

use crate::git::patch::{Hunk, Line, LineKind};

/// The unchanged lines shown before and after a change.
const CONTEXT: usize = 3;

/// The most lines the search passes, so that one call can't keep Rook busy.
/// Texts that repeat a line by the thousand could need billions.
const WORK_LIMIT: usize = 100_000_000;

/// Why no diff was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TooMuch {
    /// More lines than the limit would be added and removed.
    Lines,
    /// Finding that out, or which lines, would take too long.
    Work,
}

/// The changes from one text to another.
pub struct Diff {
    pub hunks: Vec<Hunk>,
    pub added: usize,
    pub removed: usize,
}

/// One line of the way from the old text to the new.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    Keep,
    Remove,
    Add,
}

/// The diff of two texts by whole lines, a line's ending included, unless more
/// than `limit` lines would be added and removed together.
pub fn diff(old: &[u8], new: &[u8], limit: usize) -> Result<Diff, TooMuch> {
    diff_within(old, new, limit, WORK_LIMIT)
}

/// `diff`, whose search gives up after passing `work` lines.
fn diff_within(old: &[u8], new: &[u8], limit: usize, work: usize) -> Result<Diff, TooMuch> {
    let old = lines_of(old);
    let new = lines_of(new);
    let (old_numbers, new_numbers, unmatched) = numbered(&old, &new);
    // Lines that one text has more of must change: a no without a search.
    if unmatched > limit {
        return Err(TooMuch::Lines);
    }
    let steps = steps(&old_numbers, &new_numbers, limit, work)?;
    let count = |wanted: Step| steps.iter().filter(|step| **step == wanted).count();
    Ok(Diff {
        added: count(Step::Add),
        removed: count(Step::Remove),
        hunks: hunks(&old, &new, &steps),
    })
}

/// Each line with its `\n`, so that a last line without one differs from the
/// same line with one.
fn lines_of(text: &[u8]) -> Vec<&[u8]> {
    text.split_inclusive(|&byte| byte == b'\n').collect()
}

/// Each line as a number, the same for the same bytes, so that two lines are
/// compared at once however long they are. Also how many lines one text has
/// more often than the other.
fn numbered(old: &[&[u8]], new: &[&[u8]]) -> (Vec<usize>, Vec<usize>, usize) {
    let mut numbers = HashMap::new();
    // How often each line is in `new`, less how often in `old`.
    let mut more: Vec<isize> = Vec::new();
    let mut number_of = |line, times| {
        let number = *numbers.entry(line).or_insert(more.len());
        if number == more.len() {
            more.push(0);
        }
        more[number] += times;
        number
    };
    let old = old.iter().map(|line| number_of(*line, -1)).collect();
    let new = new.iter().map(|line| number_of(*line, 1)).collect();
    let unmatched = more.iter().map(|times| times.unsigned_abs()).sum();
    (old, new, unmatched)
}

/// The whole way from `old` to `new`, with the fewest lines added and removed.
fn steps(old: &[usize], new: &[usize], limit: usize, work: usize) -> Result<Vec<Step>, TooMuch> {
    // What both begin and end with needs no search.
    let before = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[before..], &new[before..]);
    let ends = old.iter().rev().zip(new.iter().rev());
    let after = ends.take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[..old.len() - after], &new[..new.len() - after]);
    let middle = shortest(old, new, limit, work)?;
    let mut steps = vec![Step::Keep; before];
    steps.extend(middle);
    steps.resize(steps.len() + after, Step::Keep);
    Ok(steps)
}

/// Myers' search. After `edits` lines added or removed, a path stands on one of
/// the diagonals `old line - new line = 2 * index - edits`, and `reached` holds
/// how many old lines the best path on each has passed.
fn shortest(
    old: &[usize],
    new: &[usize],
    limit: usize,
    mut work: usize,
) -> Result<Vec<Step>, TooMuch> {
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for edits in 0..=limit.min(old.len() + new.len()) {
        let mut row = Vec::with_capacity(edits + 1);
        for index in 0..=edits {
            let mut at_old = match rows.last() {
                None => 0,
                Some(last) if adds(last, index, edits) => last[index],
                Some(last) => last[index - 1] + 1,
            };
            // `at_old - at_new` is the diagonal. Follow the lines both share.
            let mut at_new = at_old + edits - 2 * index;
            let from = at_old;
            while at_old < old.len() && at_new < new.len() && old[at_old] == new[at_new] {
                at_old += 1;
                at_new += 1;
            }
            work = work.checked_sub(at_old - from).ok_or(TooMuch::Work)?;
            row.push(at_old);
            if at_old >= old.len() && at_new >= new.len() {
                return Ok(walk_back(&rows, index, old.len(), new.len()));
            }
        }
        rows.push(row);
    }
    Err(TooMuch::Lines)
}

/// Whether the best way to diagonal `index` after `edits` adds a line, rather
/// than removes one. `last` is the row before.
fn adds(last: &[usize], index: usize, edits: usize) -> bool {
    index == 0 || (index != edits && last[index - 1] < last[index])
}

/// The steps of the path that reached the end on diagonal `index`, one edit
/// after each of `rows`.
fn walk_back(rows: &[Vec<usize>], mut index: usize, old: usize, new: usize) -> Vec<Step> {
    let (mut at_old, mut at_new) = (old, new);
    let mut steps = Vec::new();
    for (before, last) in rows.iter().enumerate().rev() {
        let edits = before + 1;
        let added = adds(last, index, edits);
        if !added {
            index -= 1;
        }
        let from_old = last[index];
        let from_new = from_old + before - 2 * index;
        // The shared lines after the edit, then the edit itself.
        let edited_old = from_old + usize::from(!added);
        steps.resize(steps.len() + (at_old - edited_old), Step::Keep);
        steps.push(if added { Step::Add } else { Step::Remove });
        (at_old, at_new) = (from_old, from_new);
    }
    debug_assert_eq!(at_old, at_new);
    steps.resize(steps.len() + at_old, Step::Keep);
    steps.reverse();
    steps
}

/// The steps that are a change or near one, as runs.
fn near_changes(steps: &[Step]) -> Vec<Range<usize>> {
    let mut near: Vec<Range<usize>> = Vec::new();
    let changed = steps.iter().enumerate().filter(|(_, s)| **s != Step::Keep);
    for (at, _) in changed {
        let from = at.saturating_sub(CONTEXT);
        let to = steps.len().min(at + CONTEXT + 1);
        match near.last_mut() {
            Some(run) if from <= run.end => run.end = to,
            _ => near.push(from..to),
        }
    }
    near
}

/// Each run of changes with the lines around it, under the line numbers of both texts.
fn hunks(old: &[&[u8]], new: &[&[u8]], steps: &[Step]) -> Vec<Hunk> {
    // How many lines of each text lie behind the step `passed`.
    let (mut old_at, mut new_at, mut passed) = (0, 0, 0);
    let mut hunks = Vec::new();
    for run in near_changes(steps) {
        // Between two runs all lines are kept, so they count in both.
        old_at += run.start - passed;
        new_at += run.start - passed;
        passed = run.end;
        let (old_from, new_from) = (old_at, new_at);
        let mut lines = Vec::new();
        for step in &steps[run] {
            let (kind, text) = match step {
                Step::Keep => (LineKind::Context, old[old_at]),
                Step::Remove => (LineKind::Removed, old[old_at]),
                Step::Add => (LineKind::Added, new[new_at]),
            };
            let in_old = kind != LineKind::Added;
            let in_new = kind != LineKind::Removed;
            lines.push(Line {
                kind,
                old: in_old.then(|| number(old_at + 1)),
                new: in_new.then(|| number(new_at + 1)),
                bytes: text.strip_suffix(b"\n").unwrap_or(text).to_vec(),
                no_newline: !text.ends_with(b"\n"),
            });
            old_at += usize::from(in_old);
            new_at += usize::from(in_new);
        }
        // As Git counts: a side without lines names the line before it.
        let start = |from: usize, to: usize| number(from + usize::from(to > from));
        hunks.push(Hunk {
            old_start: start(old_from, old_at),
            old_lines: number(old_at - old_from),
            new_start: start(new_from, new_at),
            new_lines: number(new_at - new_from),
            lines,
            cut: false,
        });
    }
    hunks
}

/// A line's number. The texts are far too small to have more.
fn number(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
