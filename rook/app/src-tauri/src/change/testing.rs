//! Texts for the tests of changes that Rook can't show.

/// An old and a new text, each under the size limit, that take too long to
/// compare: single lines far apart, where the long and the short gaps between
/// them change places.
pub fn spread() -> (String, String) {
    let text = |odd_is_long: bool, jitter: usize| -> String {
        let line = |at: usize| {
            let gap = if (at % 2 == 1) == odd_is_long {
                1500
            } else {
                500
            };
            "\n".repeat(gap + at % jitter) + "a\n"
        };
        (0..999).map(line).collect()
    };
    (text(true, 7), text(false, 5))
}
