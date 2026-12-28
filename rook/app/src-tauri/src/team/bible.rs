//! The agent bible: the `AGENTS.md` at the top of a project's folder, which
//! every role gets whole. Rook reads it itself, by the rules for any other read,
//! because an engine would follow a link out of the project.

use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use serde_json::json;

use crate::memory::EngineKind;
use crate::policy::{Action, Call, Field, Mode, Policy, Session, Tool, Verdict};

const NAME: &str = "AGENTS.md";

const READ: Tool = Tool {
    name: "read",
    action: Action::Read,
    fields: &[("path", Field::Path)],
};

/// What Rook found of a project's rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bible {
    /// There is no such file, or nothing in it.
    None,
    Whole(String),
    /// Longer than the model has room for. It is never cut: half the rules
    /// would pass for all of them.
    TooLong,
    /// It is there, and Rook doesn't use it. Why, for the owner.
    Unusable(String),
}

impl Bible {
    /// The rules of the project in `folder`, a real path, for a model of the
    /// kind `engine`, if they take at most `limit` bytes.
    pub fn read(policy: &Policy, engine: EngineKind, folder: &Path, limit: usize) -> Bible {
        read(policy, engine, folder, limit).unwrap_or_else(Bible::Unusable)
    }

    /// What the owner is told where the model doesn't get the rules.
    pub fn note(&self) -> Option<String> {
        match self {
            Bible::None | Bible::Whole(_) => None,
            Bible::TooLong => Some(format!(
                "The project's {NAME} is too long for this model, so it was told to read the file \
                 itself."
            )),
            Bible::Unusable(why) => Some(format!(
                "The model was not given the project's {NAME}: {why}."
            )),
        }
    }
}

fn read(policy: &Policy, engine: EngineKind, folder: &Path, limit: usize) -> Result<Bible, String> {
    let session = Session {
        folder: folder.to_path_buf(),
        mode: Mode::AskAlways,
        engine,
    };
    let call = Call::read(&[READ], READ.name, json!({ "path": NAME }));
    let call = call.map_err(|why| why.for_owner())?;
    let approval = match policy.judge(&session, call) {
        Verdict::Ask(approval) => approval,
        Verdict::Refuse(why) => return Err(why.for_owner()),
    };
    let [target] = approval.targets.as_slice() else {
        return Err("Rook could not tell which file it is".into());
    };
    if target.path != folder.join(NAME) {
        return Err("it is a link".into());
    }
    if target.is_folder() == Some(true) {
        return Err("it is a folder".into());
    }
    let Some(file) = target.open().map_err(|why| why.for_owner())? else {
        return Ok(Bible::None);
    };
    let meta = file.metadata().map_err(|error| error.to_string())?;
    if meta.nlink() > 1 {
        return Err("the file has a second name elsewhere".into());
    }
    let mut bytes = Vec::new();
    // One byte more shows that there is more.
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > limit {
        return Ok(Bible::TooLong);
    }
    let text = String::from_utf8(bytes).map_err(|_| "it is not plain text".to_string())?;
    Ok(match text.trim().is_empty() {
        true => Bible::None,
        false => Bible::Whole(text),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::testing::Scratch;

    const LIMIT: usize = 100;

    fn found(scratch: &Scratch) -> Bible {
        let policy = Policy::new(scratch.var(&[])).unwrap();
        Bible::read(&policy, EngineKind::Local, &scratch.project(), LIMIT)
    }

    /// A project kept under a name that may hold secrets: its rules are a file a
    /// cloud chat never reads.
    #[test]
    fn the_cloud_gets_the_rules_only_by_its_own_rules_for_a_read() {
        let s = Scratch::new("bible-cloud");
        let folder = s.project().join("secrets");
        s.file(&folder.join(NAME), "be kind");
        let policy = Policy::new(s.var(&[])).unwrap();
        let read = |engine| Bible::read(&policy, engine, &folder, LIMIT);
        assert_eq!(read(EngineKind::Local), Bible::Whole("be kind".into()));
        let cloud = read(EngineKind::Cloud);
        let note = cloud.note().unwrap_or_default();
        assert!(matches!(cloud, Bible::Unusable(_)), "{cloud:?}");
        assert!(note.contains("may hold a password"), "{note}");
    }

    fn unusable(scratch: &Scratch, why: &str) {
        let bible = found(scratch);
        let note = bible.note().unwrap_or_default();
        assert!(matches!(bible, Bible::Unusable(_)), "{bible:?}");
        assert!(note.contains(why), "{note}");
    }

    #[test]
    fn a_project_without_rules_has_none() {
        let s = Scratch::new("bible-none");
        assert_eq!(found(&s), Bible::None);
        s.file(&s.project().join(NAME), " \n");
        assert_eq!(found(&s), Bible::None);
        assert_eq!(found(&s).note(), None);
    }

    #[test]
    fn the_rules_are_given_whole_or_not_at_all() {
        let s = Scratch::new("bible-whole");
        let file = s.project().join(NAME);
        let fits = "é".repeat(LIMIT / 2);
        s.file(&file, &fits);
        assert_eq!(found(&s), Bible::Whole(fits.clone()));
        assert_eq!(found(&s).note(), None);

        s.file(&file, &format!("{fits}x"));
        assert_eq!(found(&s), Bible::TooLong);
        assert!(found(&s).note().unwrap().contains("too long"));
    }

    #[test]
    fn rules_that_lead_to_another_file_are_not_used() {
        let s = Scratch::new("bible-link");
        let (file, other) = (s.project().join(NAME), s.project().join("other.md"));
        s.file(&other, "be kind");
        s.link(&other, &file);
        unusable(&s, "it is a link");

        let s = Scratch::new("bible-hard");
        let (file, other) = (s.project().join(NAME), s.project().join("other.md"));
        s.file(&other, "be kind");
        s.hard_link(&other, &file);
        unusable(&s, "second name");
    }

    #[test]
    fn rules_outside_the_project_are_refused() {
        let s = Scratch::new("bible-outside");
        let other = s.home().join("private.md");
        s.file(&other, "secret words");
        s.link(&other, &s.project().join(NAME));
        let bible = found(&s);
        assert!(matches!(bible, Bible::Unusable(_)), "{bible:?}");
        assert!(!format!("{bible:?}").contains("secret words"));
    }

    #[test]
    fn a_folder_with_the_name_is_not_used() {
        let s = Scratch::new("bible-folder");
        s.dir(&s.project().join(NAME));
        unusable(&s, "it is a folder");
    }

    #[test]
    fn a_file_that_is_not_text_is_not_used() {
        let s = Scratch::new("bible-bytes");
        let file = s.project().join(NAME);
        s.file(&file, "");
        std::fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
        unusable(&s, "not plain text");
    }
}
