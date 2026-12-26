//! What `rook` accepts on its command line, and the exit codes it ends with.
//! The Super+Space menu's Ask Rook row reads these codes (#85).

use std::ffi::OsString;
use std::path::PathBuf;

use crate::instance::{self, Claim, Instance, MAX_ASK_BYTES};
use crate::version::VERSION;

/// The hand-over worked, or Rook started and ran until it was closed.
pub const EXIT_OK: u8 = 0;
/// The command line was wrong; nothing was sent and nothing started.
pub const EXIT_USAGE: u8 = 2;
/// A Rook is running (it holds the lock) but did not confirm the request in
/// time. The text may still appear, so a caller must not retry by itself.
pub const EXIT_NOT_ANSWERING: u8 = 3;
/// The private channel could not be made or is not safe to use.
pub const EXIT_NO_CHANNEL: u8 = 4;

pub const USAGE: &str = "usage: rook [--ask TEXT | --version]\n\
  rook         open Rook, or bring the open one forward\n\
  rook --ask   put TEXT in the open Rook's message box; it is not sent\n\
  rook --version  print the version\n\
exit codes: 0 done, 2 bad command line, 3 not confirmed in time, 4 no safe channel";

#[derive(Debug, PartialEq, Eq)]
pub enum Cli {
    /// Open Rook, or bring the open one forward.
    Start,
    /// As `Start`, and put this text in the message box.
    Ask(String),
    Help,
    Version,
}

/// Reads the arguments after the program name. The word after `--ask` is the
/// text whatever it looks like, so `--ask --help` asks "--help".
pub fn parse<I: IntoIterator<Item = OsString>>(args: I) -> Result<Cli, String> {
    let mut args = args.into_iter();
    let Some(first) = args.next() else {
        return Ok(Cli::Start);
    };
    let cli = match first.to_str() {
        Some("-h" | "--help") => Cli::Help,
        Some("--version") => Cli::Version,
        Some("--ask") => {
            let text = args.next().ok_or("--ask needs the text to ask")?;
            let text = text
                .into_string()
                .map_err(|_| "the --ask text is not valid UTF-8")?;
            if text.len() > MAX_ASK_BYTES {
                return Err(format!("the --ask text is over {MAX_ASK_BYTES} bytes"));
            }
            Cli::Ask(text)
        }
        _ => return Err(format!("unknown argument {first:?}")),
    };
    match args.next() {
        None => Ok(cli),
        Some(extra) => Err(format!("unexpected argument {extra:?}")),
    }
}

/// A call that became the running Rook, and the text it was started with,
/// empty if none.
pub struct First {
    pub instance: Instance,
    pub text: String,
}

/// Everything a call does before there is a window: reads its arguments, then
/// hands its request to the running Rook or becomes the running Rook.
/// `channel` is the folder from `instance::channel_dir`. `Err` holds the exit
/// code of a call that ends here.
pub fn begin(
    args: impl IntoIterator<Item = OsString>,
    channel: Option<PathBuf>,
) -> Result<First, u8> {
    let text = match parse(args) {
        Ok(Cli::Help) => {
            println!("{USAGE}");
            return Err(EXIT_OK);
        }
        Ok(Cli::Version) => {
            println!("rook {VERSION}");
            return Err(EXIT_OK);
        }
        Ok(Cli::Start) => String::new(),
        Ok(Cli::Ask(text)) => text,
        Err(message) => return Err(fail(format!("{message}\n{USAGE}"), EXIT_USAGE)),
    };
    let Some(dir) = channel else {
        let message = "XDG_RUNTIME_DIR is not set to an absolute path";
        return Err(fail(message, EXIT_NO_CHANNEL));
    };
    match instance::claim(&dir, &text) {
        Ok(Claim::First(instance)) => Ok(First { instance, text }),
        Ok(Claim::HandedOver) => Err(EXIT_OK),
        Err(error @ instance::Error::NotAnswering) => Err(fail(error, EXIT_NOT_ANSWERING)),
        Err(error) => Err(fail(error, EXIT_NO_CHANNEL)),
    }
}

/// Says on stderr why the call failed, and gives back its exit code.
fn fail(message: impl std::fmt::Display, code: u8) -> u8 {
    eprintln!("rook: {message}");
    code
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt;

    fn parse_strs(args: &[&str]) -> Result<Cli, String> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn no_arguments_starts_rook() {
        assert_eq!(parse_strs(&[]), Ok(Cli::Start));
    }

    #[test]
    fn the_ask_text_arrives_unchanged() {
        for text in [
            "",
            "a 'b' \"c\"\nd",
            "--help",
            "-x",
            "$(touch x); `y`",
            "grüße 日本語 🙂",
        ] {
            assert_eq!(parse_strs(&["--ask", text]), Ok(Cli::Ask(text.into())));
        }
    }

    #[test]
    fn ask_needs_exactly_one_text() {
        assert!(parse_strs(&["--ask"]).is_err());
        assert!(parse_strs(&["--ask", "a", "b"]).is_err());
        assert!(parse_strs(&["--ask", "a", "--ask", "b"]).is_err());
    }

    #[test]
    fn other_arguments_are_refused() {
        assert!(parse_strs(&["hello"]).is_err());
        assert!(parse_strs(&["--ask=hello"]).is_err());
        assert!(parse_strs(&["--help", "x"]).is_err());
        assert_eq!(parse_strs(&["--help"]), Ok(Cli::Help));
    }

    #[test]
    fn version_is_answered_without_starting_or_a_channel() {
        assert_eq!(parse_strs(&["--version"]), Ok(Cli::Version));
        assert!(parse_strs(&["--version", "x"]).is_err());
        let code = begin([OsString::from("--version")], None).err();
        assert_eq!(code, Some(EXIT_OK));
    }

    #[test]
    fn text_that_is_not_utf8_or_too_long_is_refused() {
        let bad = OsString::from_vec(vec![0xff, 0xfe]);
        assert!(parse([OsString::from("--ask"), bad]).is_err());
        let long = "x".repeat(MAX_ASK_BYTES + 1);
        assert!(parse_strs(&["--ask", &long]).is_err());
    }
}
