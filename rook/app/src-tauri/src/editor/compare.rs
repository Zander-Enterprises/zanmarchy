//! Which lines of the owner's text and of the disk's are only on one side, for
//! the editor's comparison. The search is the one of the chat's change cards.

use serde::Serialize;

use crate::change::{LINE_LIMIT, TooMuch, diff_lines};
use crate::git::patch::LineKind;

/// What Compare marks. Lines are numbered from 1.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Compared {
    Marked {
        mine: Vec<u32>,
        disk: Vec<u32>,
    },
    /// The search gave up, so nothing is marked.
    TooMuch {
        reason: String,
    },
}

/// Compares whole lines, a line's ending included.
pub fn compare(mine: &str, disk: &str) -> Compared {
    let diff = match diff_lines(mine.as_bytes(), disk.as_bytes(), LINE_LIMIT) {
        Ok(diff) => diff,
        Err(why) => return gave_up(why),
    };
    let lines: Vec<_> = diff.hunks.iter().flat_map(|hunk| &hunk.lines).collect();
    let numbers = |kind: LineKind| {
        lines
            .iter()
            .filter(|line| line.kind == kind)
            .filter_map(|line| line.old.filter(|_| kind == LineKind::Removed).or(line.new))
            .collect()
    };
    Compared::Marked {
        mine: numbers(LineKind::Removed),
        disk: numbers(LineKind::Added),
    }
}

fn gave_up(why: TooMuch) -> Compared {
    let reason = match why {
        TooMuch::Lines => format!("more than {LINE_LIMIT} lines differ"),
        TooMuch::Work => "finding the lines that differ would take too long".into(),
    };
    Compared::TooMuch { reason }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marked(mine: &str, disk: &str) -> (Vec<u32>, Vec<u32>) {
        match compare(mine, disk) {
            Compared::Marked { mine, disk } => (mine, disk),
            Compared::TooMuch { reason } => panic!("it gave up: {reason}"),
        }
    }

    #[test]
    fn the_lines_only_on_one_side_are_numbered_on_that_side() {
        let mine = "a\nmine\nb\nc\nd\ne\nf\ng\nh\ni\n";
        let disk = "a\nb\nc\nd\ne\nf\ng\nh\ntheirs\nmore\ni\n";
        assert_eq!(marked(mine, disk), (vec![2], vec![9, 10]));
        assert_eq!(marked(mine, mine), (vec![], vec![]));
        assert_eq!(marked("", "new\n"), (vec![], vec![1]));
    }

    #[test]
    fn a_line_with_another_ending_differs() {
        assert_eq!(marked("a\r\nb\n", "a\nb\n"), (vec![1], vec![1]));
    }

    #[test]
    fn it_gives_up_on_too_many_lines_and_says_why() {
        let one_side: String = (0..=LINE_LIMIT).map(|at| format!("{at}\n")).collect();
        let Compared::TooMuch { reason } = compare("", &one_side) else {
            panic!("it should give up");
        };
        assert_eq!(reason, "more than 2000 lines differ");
    }
}
