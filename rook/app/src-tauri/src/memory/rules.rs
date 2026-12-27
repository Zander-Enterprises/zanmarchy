//! What a note may say. Every way of saving or editing one goes through
//! `NoteText::new`. See docs/rook-memory.md, also for what this can't catch.

use crate::chat::view::Private;

/// The longest note, in characters. Every note a chat gets takes room from the
/// conversation, and a local model has little of it: 500 characters are a few
/// sentences, roughly 125 tokens.
pub const LIMIT: usize = 500;

const EMPTY: &str = "The note is empty.";
const SECRET: &str = "This looks like it holds a password, key or token, so Rook did not save it. \
    Write where it is kept instead.";

/// How the keys and tokens of common services begin.
const PREFIXES: [&str; 21] = [
    "sk-",
    "sk_live_",
    "rk_live_",
    "vck_",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xoxr-",
    "xapp-",
    "AKIA",
    "ASIA",
    "AIza",
    "hf_",
    "npm_",
];

/// Words that a password or key is written after. `_` and `-` read as a space.
const LABELS: [&str; 11] = [
    "password",
    "passwd",
    "passphrase",
    "passcode",
    "pwd",
    "secret",
    "token",
    "api key",
    "apikey",
    "access key",
    "private key",
];

/// The text of a note that passed the rules. `Debug` doesn't show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteText(Private<String>);

impl NoteText {
    /// The note without the space around it, or why it can't be kept. The
    /// reason never repeats the text.
    pub fn new(text: &str) -> Result<NoteText, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err(EMPTY.into());
        }
        if text.chars().count() > LIMIT {
            return Err(format!("A note has at most {LIMIT} characters."));
        }
        if holds_secret(text) {
            return Err(SECRET.into());
        }
        Ok(NoteText(Private(text.to_string())))
    }

    pub fn as_str(&self) -> &str {
        &self.0.0
    }
}

fn holds_secret(text: &str) -> bool {
    holds_key_block(text)
        || holds_token(text)
        || holds_address_password(text)
        || holds_named_value(text)
}

/// The first line of a private key file, SSH, TLS or PGP.
fn holds_key_block(text: &str) -> bool {
    let upper = text.to_ascii_uppercase();
    upper.contains("PRIVATE KEY-----") || upper.contains("PRIVATE KEY BLOCK-----")
}

fn holds_token(text: &str) -> bool {
    let is_part = |c: char| c.is_ascii_alphanumeric() || "_-.".contains(c);
    text.split(|c| !is_part(c))
        .any(|word| is_signed_token(word) || word.split('.').any(is_prefixed_token))
}

/// A known beginning and then a long random run.
fn is_prefixed_token(word: &str) -> bool {
    let is_random = |rest: &str| {
        rest.len() >= 16
            && rest
                .bytes()
                .any(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase())
    };
    PREFIXES
        .iter()
        .any(|prefix| word.strip_prefix(prefix).is_some_and(is_random))
}

/// A JSON web token: three long runs with dots between, the first one `{"…`
/// in base64.
fn is_signed_token(word: &str) -> bool {
    let long_parts = word.split('.').take(3).filter(|part| part.len() >= 8);
    word.starts_with("eyJ") && long_parts.count() == 3
}

/// `scheme://name:password@host`.
fn holds_address_password(text: &str) -> bool {
    let ends = |c: char| c.is_whitespace() || "/?#'\"<>`".contains(c);
    text.split("://").skip(1).any(|rest| {
        let authority = rest.split(ends).next().unwrap_or_default();
        let sign_in = authority.rsplit_once('@');
        sign_in.is_some_and(|(user, _)| user.contains(':'))
    })
}

/// A label and then its value: `password: x`, `API_KEY=x`, `the token is x1`.
fn holds_named_value(text: &str) -> bool {
    let lower = text.to_lowercase();
    // Each replaced character is one byte, so a place here is the same in `lower`.
    let spaced = lower.replace(['_', '-'], " ");
    LABELS.iter().any(|label| {
        spaced
            .match_indices(label)
            .any(|(at, _)| gives_value(&lower[at + label.len()..]))
    })
}

/// Whether what follows a label gives its value. After `:` or `=` anything
/// does. After "is" only a word with a digit or a sign in it, so that "the
/// password is in the manager" stays a note.
fn gives_value(after: &str) -> bool {
    let padding = |c: char| c.is_whitespace() || "\"'`".contains(c);
    let after = after.trim_start_matches(padding);
    if let Some(value) = after.strip_prefix([':', '=']) {
        // `token::Kind` is a path in code.
        let is_path = value.starts_with(':');
        return !is_path && !value.trim_start_matches(padding).is_empty();
    }
    let Some(value) = after.strip_prefix("is ") else {
        return false;
    };
    let word = value.split_whitespace().next().unwrap_or_default();
    let word = word.trim_end_matches(['.', ',', ';', '!', '?', ')']);
    word.chars()
        .any(|c| c.is_ascii_digit() || "!@#$%^&*+=~".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(text: &str) -> bool {
        NoteText::new(text) == Err(SECRET.into())
    }

    #[test]
    fn a_note_is_kept_without_the_space_around_it() {
        let note = NoteText::new(" \n Use tabs.\t").unwrap();
        assert_eq!(note.as_str(), "Use tabs.");
        assert_eq!(format!("{note:?}"), "NoteText((private))");
    }

    #[test]
    fn an_empty_note_is_refused() {
        for text in ["", "   ", "\n\t "] {
            assert_eq!(NoteText::new(text), Err(EMPTY.into()), "{text:?}");
        }
    }

    #[test]
    fn a_note_has_at_most_the_limit_in_characters_not_bytes() {
        let full = "ö".repeat(LIMIT);
        assert!(NoteText::new(&format!("  {full}  ")).is_ok());
        let said = NoteText::new(&format!("{full}ö")).unwrap_err();
        assert!(said.contains("500"), "{said}");
    }

    /// The made-up secrets are put together here, so that no whole one is in
    /// the source for a scanner to stop at.
    #[test]
    fn keys_and_tokens_of_a_known_shape_are_refused() {
        let random = "A1b2C3d4E5f6G7h8";
        for prefix in PREFIXES {
            let text = format!("use {prefix}{random} for it");
            assert!(refused(&text), "{prefix}");
        }
        // A digit alone or a capital alone makes the run random.
        for rest in ["abcdefgh1jklmnop", "abcdefghIjklmnop"] {
            assert!(refused(&format!("ghp_{rest}")), "{rest}");
        }
        let token = format!("ghp_{random}");
        for text in [format!("({token})"), format!("see.{token}.")] {
            assert!(refused(&text), "{text}");
        }
        let signed = format!("eyJ{random}.{random}.{random}");
        assert!(refused(&signed), "{signed}");
        for head in ["", "RSA ", "OPENSSH ", "ENCRYPTED "] {
            let block = format!("-----BEGIN {head}PRIVATE {}-----", "KEY");
            assert!(refused(&block), "{block}");
        }
        assert!(refused(&format!(
            "-----begin pgp private {} block-----",
            "key"
        )));
    }

    #[test]
    fn what_only_resembles_a_token_is_kept() {
        for text in [
            // Too short after the beginning.
            "ghp_A1b2C3d4E5f6G7h",
            // Long enough, but neither a digit nor a capital.
            "sk-learn-is-a-python-library",
            // The beginning is inside a word.
            "the task-A1b2C3d4E5f6G7h8 branch",
            // Not three long runs.
            "eyJA1b2C3d4.A1b2C3d4E5f6",
            "eyJA1b2C3d4.short.A1b2C3d4E5f6",
            "abcA1b2C3d4.A1b2C3d4E5.A1b2C3d4E5",
            "-----BEGIN PUBLIC KEY-----",
        ] {
            assert!(NoteText::new(text).is_ok(), "{text}");
        }
    }

    #[test]
    fn a_password_in_an_address_is_refused() {
        assert!(refused("clone https://me:hunter@example.com/r.git"));
        for text in [
            "clone ssh://git@example.com:2222/r.git",
            "see https://example.com:8080/a?b=c",
            "see https://example.com/a:b@c",
            "write me:you@example.com",
        ] {
            assert!(NoteText::new(text).is_ok(), "{text}");
        }
    }

    #[test]
    fn a_value_written_after_its_label_is_refused() {
        for label in LABELS {
            assert!(refused(&format!("{label}: abc")), "{label}");
        }
        for text in [
            "Password=abc",
            "DB_PASSWORD = abc",
            "the API-key: abc",
            "AWS_SECRET_ACCESS_KEY=abc",
            r#"{"token": "abc"}"#,
            "My password is hunter2.",
            "The pwd is 'p@ss'",
            "the token   is abc!def",
            "secret\nis 1234",
            // The first mention is harmless, the second isn't.
            "The password is in the manager. Old password: abc",
        ] {
            assert!(refused(text), "{text}");
        }
    }

    #[test]
    fn talk_about_a_password_is_kept() {
        for text in [
            "The password is in the manager.",
            "My password is case-sensitive!",
            "The password is",
            "Never write a password here",
            "password:",
            "token: \"\"",
            "Use token::Kind for it",
            "passwords: use the manager",
            "The tokenizer is v2",
            "the secret ingredient: garlic",
        ] {
            assert!(NoteText::new(text).is_ok(), "{text}");
        }
    }
}
