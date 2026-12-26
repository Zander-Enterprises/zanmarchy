//! Searching every chat's title, folder and messages. It is a plain scan, so
//! there is no second copy of the chats that deleting one would have to reach.

use super::{Session, Store, StoreError};

/// The characters shown before and after what matched.
const BEFORE: usize = 30;
const AFTER: usize = 60;
/// How far around a match the text is read for them, as rows of blanks shrink.
const WINDOW: usize = 200;

/// What is searched for. Never part of any SQL, and never logged.
pub struct Needle {
    folded: String,
    chars: usize,
}

/// What matched, with a little of what stands around it, each part on one line.
pub struct Piece {
    pub before: String,
    pub found: String,
    pub after: String,
}

/// A chat that matched.
pub struct Match {
    pub session: Session,
    /// The start of its first question, as `sessions_with_questions` has it.
    pub question: Option<String>,
    pub piece: Piece,
}

/// Upper and lower case are alike, and so is every blank. One character for one,
/// so that a match's place in the folded text is its place in the text.
fn fold(c: char) -> char {
    if c.is_whitespace() {
        return ' ';
    }
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    match c.to_lowercase().next() {
        // The Greek sigma that ends a word.
        Some('ς') => 'σ',
        Some(lower) => lower,
        None => c,
    }
}

fn one_line(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    for c in text.chars() {
        if !c.is_whitespace() {
            line.push(c);
        } else if !line.ends_with(' ') {
            line.push(' ');
        }
    }
    line
}

impl Needle {
    /// None if there is nothing but blanks to search for.
    pub fn new(text: &str) -> Option<Needle> {
        let folded: String = text.trim().chars().map(fold).collect();
        let chars = folded.chars().count();
        (chars > 0).then_some(Needle { folded, chars })
    }

    /// The first place in `text` that matches. `buffer` is room for the folded
    /// text, kept between calls.
    fn find(&self, text: &str, buffer: &mut String) -> Option<Piece> {
        buffer.clear();
        buffer.extend(text.chars().map(fold));
        let at = buffer.find(&self.folded)?;
        let skipped = buffer[..at].chars().count();
        let byte_of = |from: usize, chars: usize| {
            let found = text[from..].char_indices().nth(chars);
            found.map_or(text.len(), |(byte, _)| from + byte)
        };
        let from = byte_of(0, skipped);
        let to = byte_of(from, self.chars);
        Some(cut(text, from, to))
    }
}

/// The piece around the bytes `from..to` of `text`. "…" says that more is there.
fn cut(text: &str, from: usize, to: usize) -> Piece {
    let start = text[..from]
        .char_indices()
        .nth_back(WINDOW - 1)
        .map_or(0, |(byte, _)| byte);
    let mut before = one_line(&text[start..from]);
    let over = before.chars().count().saturating_sub(BEFORE);
    before = before.chars().skip(over).collect();
    if over > 0 || start > 0 {
        before.insert(0, '…');
    }
    let end = text[to..]
        .char_indices()
        .nth(WINDOW)
        .map_or(text.len(), |(byte, _)| to + byte);
    let near = one_line(&text[to..end]);
    let mut after: String = near.chars().take(AFTER).collect();
    if after.len() < near.len() || end < text.len() {
        after.push('…');
    }
    Piece {
        before,
        found: one_line(&text[from..to]),
        after,
    }
}

impl Store {
    /// The chats that match, the one used last first, at most `limit` of them,
    /// and whether there are more. `heading` gives what stands over a chat in the
    /// list, which counts too; `question_limit` is how much of the first
    /// question it gets. The piece is from the first message that matches, or
    /// else from the heading.
    pub fn search(
        &self,
        needle: &Needle,
        limit: usize,
        question_limit: u32,
        heading: impl Fn(&Session, Option<&str>) -> [String; 2],
    ) -> Result<(Vec<Match>, bool), StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT content FROM messages WHERE session_id = ?1 ORDER BY id")?;
        let mut buffer = String::new();
        let mut matches = Vec::new();
        for (session, question) in self.sessions_with_questions(question_limit)? {
            let mut rows = statement.query([session.id.0])?;
            let mut piece = None;
            while piece.is_none()
                && let Some(row) = rows.next()?
            {
                let content = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
                piece = needle.find(content, &mut buffer);
            }
            let piece = piece.or_else(|| {
                let words = heading(&session, question.as_deref());
                words.iter().find_map(|text| needle.find(text, &mut buffer))
            });
            let Some(piece) = piece else {
                continue;
            };
            if matches.len() == limit {
                return Ok((matches, true));
            }
            matches.push(Match {
                session,
                question,
                piece,
            });
        }
        Ok((matches, false))
    }
}
