//! Opens a file in conflict in the owner's own editor. Nothing a repository
//! holds chooses the program: not its config, and not the kind of the file.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::super::read::{Name, Reader};
use super::MergeError;
use super::now::going;

/// Omarchy's own command. It starts the editor chosen in the desktop's
/// defaults, which is a file in the owner's home folder.
#[cfg(not(test))]
const LAUNCHER: &str = "omarchy-launch-editor";

/// The program that opens a file, and the folder it starts in.
#[derive(Clone, Debug)]
pub struct Editor {
    program: PathBuf,
    /// Never the repository: an editor can run settings it finds where it
    /// starts, such as `.nvim.lua`.
    home: PathBuf,
}

impl Editor {
    /// Not there in tests, so that none can start the real one.
    #[cfg(not(test))]
    pub fn of_the_owner() -> Result<Editor, MergeError> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let home = home.filter(|home| home.is_absolute());
        let home = home.ok_or_else(|| MergeError::NotOpened("HOME is not set".into()))?;
        Ok(Editor {
            program: LAUNCHER.into(),
            home,
        })
    }

    #[cfg(test)]
    pub(in crate::git) fn at(program: PathBuf, home: PathBuf) -> Editor {
        Editor { program, home }
    }
}

/// Opens a file, only while it is in conflict and a plain file. The editor goes
/// on by itself, so nothing here says when the owner is done.
pub fn open(reader: &Reader<'_>, editor: &Editor, path: &Name) -> Result<(), MergeError> {
    let going = going(reader)?;
    let mut changes = going.status.changes.iter();
    if !changes.any(|change| change.path == *path && change.conflict.is_some()) {
        return Err(MergeError::NotInConflict(path.clone()));
    }
    let not_opened = |e: std::io::Error| MergeError::NotOpened(e.to_string());
    // Whole, so that no name can act as an option.
    let file = reader.path.canonicalize().map_err(not_opened)?.join(path);
    let is_plain = file.symlink_metadata().is_ok_and(|meta| meta.is_file());
    if !is_plain || reader.is_blocked(path) {
        return Err(MergeError::NotAFile(path.clone()));
    }
    let mut child = Command::new(&editor.program)
        .arg(&file)
        .current_dir(&editor.home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(not_opened)?;
    // Only so that no ended process stays behind. It is never signalled.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::super::super::test_repo::wait_for;
    use super::super::tests::{conflict, named, stop_at_conflict};
    use super::*;

    #[test]
    fn only_the_owners_editor_opens_and_only_a_plain_file_in_conflict() {
        let r = conflict("merge-editor");
        stop_at_conflict(&r);
        let root = r.root.display().to_string();
        // What a repository could bring along to be run.
        let trap = r.script("trap", &format!("touch '{root}/trapped'"));
        r.config(&format!("[core]\n\teditor = {}\n", trap.display()));
        let program = r.script(
            "editor",
            &format!("pwd > '{root}/where'\necho \"$#:$1\" > '{root}/new'\nmv '{root}/new' '{root}/opened'"),
        );
        let home = r.root.join("home").canonicalize().unwrap();
        let editor = Editor::at(program, home.clone());

        open(&r.reader(), &editor, &named("f")).unwrap();
        wait_for(&r.root.join("opened"));
        let file = r.repo.canonicalize().unwrap().join("f");
        let opened = fs::read_to_string(r.root.join("opened")).unwrap();
        assert_eq!(opened, format!("1:{}\n", file.display()));
        let place = fs::read_to_string(r.root.join("where")).unwrap();
        assert_eq!(place, format!("{}\n", home.display()));
        assert!(!r.root.join("trapped").exists());

        fs::remove_file(r.root.join("opened")).unwrap();
        let other = open(&r.reader(), &editor, &named("same"));
        assert_eq!(other, Err(MergeError::NotInConflict(named("same"))));
        fs::remove_file(r.repo.join("f")).unwrap();
        symlink(r.root.join("home/.gitconfig"), r.repo.join("f")).unwrap();
        let link = open(&r.reader(), &editor, &named("f"));
        assert_eq!(link, Err(MergeError::NotAFile(named("f"))));
        assert!(!r.root.join("opened").exists());
    }
}
