//! How a coder hands in its files: as text in its answer, which Rook writes. A
//! write tool needs the owner's yes, and a job has nobody to ask. Each file goes
//! the way of a change in a chat: the rules, then Rook's writer.

use std::fs;
use std::path::Path;

use serde_json::json;

use super::job::Control;
use crate::change::{self, Change};
use crate::memory::EngineKind;
use crate::policy::{Action, Call, Field, Mode, Policy, Session, Tool, Verdict};
use crate::store::changes::{ChangeId, ChangeState, Planned};
use crate::writer::{self, Journal, Outcome, Unrecorded};

/// How the coder is told to answer. `read` holds it to this.
pub const FORM: &str = "Do the task in `brief` now. You can read the project's files, and you can't \
     run commands or write files: Rook writes them from your answer. Give each file you change \
     whole, from its first line to its last, also the lines that stay as they are:\n\n\
     === FILE path/from/the/top.txt ===\n\
     the whole new text of the file\n\
     === END ===\n\n\
     After the last file, say in a few words what you did.";

const BEGIN: &str = "=== FILE ";
const MARK: &str = " ===";
const END: &str = "=== END ===";

/// The call by which Rook has its rules judge a file.
const WRITE: Tool = Tool {
    name: "write",
    action: Action::Write,
    fields: &[("path", Field::Path), ("content", Field::Content)],
};

/// A file as the coder wants it.
#[derive(Debug, PartialEq, Eq)]
pub struct File {
    pub path: String,
    pub text: String,
}

/// The files in an answer. The errors are for the coder.
pub fn read(answer: &str) -> Result<Vec<File>, String> {
    let mut files: Vec<File> = Vec::new();
    let mut lines = answer.lines();
    while let Some(line) = lines.next() {
        // The text of the file before held such a line itself.
        if line.trim_end() == END {
            return Err(format!(
                "there is a line {END:?} that ends no file; no file may hold that line itself"
            ));
        }
        let Some(path) = begins(line) else {
            continue;
        };
        if files.iter().any(|file| file.path == path) {
            return Err(format!("{path:?} is there twice; give each file once"));
        }
        let mut text = Vec::new();
        loop {
            match lines.next() {
                Some(line) if line.trim_end() == END => break,
                Some(line) if begins(line).is_none() => text.push(line),
                // Half a file must never pass for a whole one.
                _ => return Err(format!("{path:?} has no line {END:?} after its text")),
            }
        }
        files.push(File {
            path: path.into(),
            text: without_fence(&text),
        });
    }
    if files.is_empty() {
        return Err(format!(
            "there is no file in your answer; begin each one with a line like {BEGIN}a.txt{MARK}"
        ));
    }
    Ok(files)
}

/// The path in the line that begins a file.
fn begins(line: &str) -> Option<&str> {
    let path = line.trim_end().strip_prefix(BEGIN)?.strip_suffix(MARK)?;
    Some(path.trim())
}

/// The lines as a file's text, without the code fence that many models put
/// around it.
fn without_fence(lines: &[&str]) -> String {
    let lines = match lines {
        [first, inner @ .., last]
            if first.starts_with("```")
                && last.trim_end() == "```"
                && !inner.iter().any(|line| line.starts_with("```")) =>
        {
            inner
        }
        all => all,
    };
    lines.iter().flat_map(|line| [line, "\n"]).collect()
}

/// Writes the files into the task's copy, if the brief names every one of them.
/// The errors are for the coder.
pub fn write(
    policy: &Policy,
    copy: &Path,
    allowed: &[String],
    files: &[File],
    control: &Control,
) -> Result<(), String> {
    let others: Vec<_> = files.iter().map(|file| file.path.as_str()).collect();
    let is_other = |path: &&&str| !allowed.iter().any(|one| one == **path);
    let others: Vec<_> = others.iter().filter(is_other).copied().collect();
    if !others.is_empty() {
        return Err(format!(
            "these files are not in the brief, so they may not be changed: {}",
            others.join(", ")
        ));
    }
    let session = Session {
        folder: copy.to_path_buf(),
        mode: Mode::ReadInFolder,
        // A team job's models run on this PC.
        engine: EngineKind::Local,
    };
    files
        .iter()
        .try_for_each(|file| write_one(policy, &session, file, control))
}

fn write_one(
    policy: &Policy,
    session: &Session,
    file: &File,
    control: &Control,
) -> Result<(), String> {
    let there = fs::read_to_string(session.folder.join(&file.path)).ok();
    let mut text = file.text.as_str();
    // The form can't say that a file has no line break at its end.
    if there
        .as_ref()
        .is_some_and(|old| !old.is_empty() && !old.ends_with('\n'))
    {
        text = text.strip_suffix('\n').unwrap_or(text);
    }
    // A second try often repeats a file that was right. Rook keeps a file's line
    // ends and its mark at the start, so those are no change.
    if there.is_some_and(|old| plain(&old) == plain(text)) {
        return Ok(());
    }
    let input = json!({ "path": file.path, "content": text });
    let call = Call::read(&[WRITE], WRITE.name, input).map_err(|why| why.to_string())?;
    let approval = match policy.judge(session, call) {
        Verdict::Ask(approval) => approval,
        Verdict::Refuse(why) => return Err(why.to_string()),
    };
    let change = change::of(&approval, policy.home()).map_err(|why| why.to_string())?;
    // What a card could not show is not covered by the owner's yes to the job.
    let Some(Change::Shown(proposal)) = change else {
        return Err(format!("Rook can't change {:?} safely", file.path));
    };
    let order = policy.approve_change(*approval, &proposal);
    let order = order.map_err(|why| why.to_string())?;
    match writer::write(&order, &InGit { control }, &mut || true) {
        Outcome::Written(_) => Ok(()),
        Outcome::NotWritten(why) | Outcome::Unknown(why) => Err(why.to_string()),
        Outcome::Stopped => Err("the job was stopped".into()),
    }
}

/// The text without what Rook keeps of a file's style by itself.
fn plain(text: &str) -> String {
    text.trim_start_matches('\u{feff}').replace("\r\n", "\n")
}

/// The record of a coder's changes is Git's: its copy began at a commit, which
/// holds every old version, and Rook commits the new ones. So nothing is kept
/// here beside that.
struct InGit<'a> {
    control: &'a Control,
}

impl Journal for InGit<'_> {
    fn record(&self, _: &Planned<'_>) -> Result<ChangeId, Unrecorded> {
        match self.still_wanted() {
            true => Ok(ChangeId(0)),
            false => Err(Unrecorded::Stopped),
        }
    }

    fn record_folder(&self, _: ChangeId, _: u64) -> Result<(), String> {
        Ok(())
    }

    fn record_file(&self, _: ChangeId, _: u64) -> Result<(), String> {
        Ok(())
    }

    fn still_wanted(&self) -> bool {
        !self.control.is_stopped()
    }

    /// A file that Rook had to leave shows up when the task's work is taken.
    fn tell(&self, _: &str) {}

    fn settle(&self, _: ChangeId, _: ChangeState, _: Option<&str>) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::testing::Scratch;

    fn file(path: &str, text: &str) -> File {
        File {
            path: path.into(),
            text: text.into(),
        }
    }

    #[test]
    fn files_are_read_from_between_their_marks() {
        let answer = "Here:\n=== FILE a.txt ===\none\n\n  two\n=== END ===\nand\n\
                      === FILE b/c.rs ===\n```rust\nfn main() {}\n```\n=== END ===\nDone.";
        let files = [
            file("a.txt", "one\n\n  two\n"),
            file("b/c.rs", "fn main() {}\n"),
        ];
        assert_eq!(read(answer).unwrap(), files);
        // A fence that belongs to the text stays.
        let answer = "=== FILE a.md ===\n```\nx\n```\ny\n```\nz\n```\n=== END ===";
        assert_eq!(
            read(answer).unwrap()[0].text,
            "```\nx\n```\ny\n```\nz\n```\n"
        );
        let empty = read("=== FILE a.txt ===\n=== END ===").unwrap();
        assert_eq!(empty, [file("a.txt", "")]);
    }

    #[test]
    fn half_a_file_or_none_is_no_hand_in() {
        for (answer, why) in [
            ("All done!", "no file in your answer"),
            ("=== FILE a.txt ===\none", "has no line"),
            (
                "=== FILE a.txt ===\none\n=== END ===\ntwo\n=== END ===",
                "ends no file",
            ),
            (
                "=== FILE a.txt ===\none\n=== FILE b.txt ===\n=== END ===",
                "has no line",
            ),
            (
                "=== FILE a.txt ===\n=== END ===\n=== FILE a.txt ===\n=== END ===",
                "twice",
            ),
        ] {
            let said = read(answer).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
    }

    #[test]
    fn a_files_line_ends_and_its_missing_last_one_stay() {
        let scratch = Scratch::new("handinstyle");
        let folder = scratch.project();
        scratch.file(&folder.join("crlf.txt"), "one\r\ntwo\r\n");
        scratch.file(&folder.join("short.txt"), "one");
        let policy = Policy::new(scratch.var(&[])).unwrap();
        let hand_in = |path: &str, text: &str| {
            let files = [file(path, text)];
            write(
                &policy,
                &folder,
                &[path.into()],
                &files,
                &Control::default(),
            )
            .unwrap();
            fs::read_to_string(folder.join(path)).unwrap()
        };
        // Repeated as it was, which is no change and no mistake.
        assert_eq!(hand_in("crlf.txt", "one\ntwo\n"), "one\r\ntwo\r\n");
        assert_eq!(hand_in("short.txt", "one\n"), "one");
        assert_eq!(hand_in("crlf.txt", "one\n2\n"), "one\r\n2\r\n");
        assert_eq!(hand_in("short.txt", "two\n"), "two");
    }

    #[test]
    fn only_the_briefs_files_are_written_and_only_where_the_rules_let_an_engine() {
        let scratch = Scratch::new("handin");
        let folder = scratch.project();
        scratch.file(&folder.join("a.txt"), "old\n");
        scratch.adopt(&folder.join("new/b.txt"));
        scratch.adopt(&folder.join("new"));
        scratch.file(&folder.join("AGENTS.md"), "rules\n");
        let policy = Policy::new(scratch.var(&[])).unwrap();
        let control = Control::default();
        let hand_in = |allowed: &[&str], files: &[File]| {
            let allowed: Vec<_> = allowed.iter().map(ToString::to_string).collect();
            write(&policy, &folder, &allowed, files, &control)
        };
        let text = |path: &str| fs::read_to_string(folder.join(path)).unwrap();

        // One wrong file, and none is written.
        let both = [file("a.txt", "new\n"), file("c.txt", "new\n")];
        assert!(hand_in(&["a.txt"], &both).unwrap_err().contains("c.txt"));
        assert_eq!(text("a.txt"), "old\n");

        let both = [file("a.txt", "new\n"), file("new/b.txt", "new\n")];
        for _ in 0..2 {
            hand_in(&["a.txt", "new/b.txt"], &both).unwrap();
            assert_eq!(
                (text("a.txt"), text("new/b.txt")),
                ("new\n".into(), "new\n".into())
            );
        }

        // The brief can't allow what Rook's rules refuse.
        for path in ["AGENTS.md", ".git/hooks/pre-commit", "../out.txt", ".env"] {
            assert!(hand_in(&[path], &[file(path, "new\n")]).is_err(), "{path}");
        }
        assert_eq!(text("AGENTS.md"), "rules\n");

        control.stop();
        assert!(
            write(
                &policy,
                &folder,
                &["a.txt".into()],
                &[file("a.txt", "x")],
                &control
            )
            .is_err()
        );
        assert_eq!(text("a.txt"), "new\n");
    }
}
