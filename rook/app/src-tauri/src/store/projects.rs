//! The folders the owner chose as projects with the system's folder chooser.
//! A folder directly in `~/Documents/Projects` is a project without being here.

use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, params};

use super::{Folder, SessionId, Store, StoreError, now_ms};

/// A chosen project's number. It is what the window names one by, so that the
/// window never gives a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProjectId(pub i64);

impl Store {
    /// Keeps `path` as a chosen project and returns its number: the one it
    /// has, if it was chosen before.
    pub fn add_project(&mut self, path: &Path) -> Result<ProjectId, StoreError> {
        Folder::Project(path.to_path_buf()).check()?;
        let bytes = path.as_os_str().as_bytes();
        self.conn.execute(
            "INSERT INTO projects (path, added_ms) VALUES (?1, ?2) ON CONFLICT (path) DO NOTHING",
            params![bytes, now_ms()],
        )?;
        let id =
            self.conn
                .query_row("SELECT id FROM projects WHERE path = ?1", [bytes], |row| {
                    row.get(0)
                })?;
        Ok(ProjectId(id))
    }

    /// The folder of the chosen project with this number, if there is one.
    pub fn project(&self, id: ProjectId) -> Result<Option<PathBuf>, StoreError> {
        let path = self
            .conn
            .query_row("SELECT path FROM projects WHERE id = ?1", [id.0], |row| {
                row.get::<_, Vec<u8>>(0)
            })
            .optional()?;
        Ok(path.map(|bytes| PathBuf::from(std::ffi::OsString::from_vec(bytes))))
    }

    /// The number of the chosen project that is exactly `path`, if it was chosen.
    pub fn project_at(&self, path: &Path) -> Result<Option<ProjectId>, StoreError> {
        let found = self
            .conn
            .query_row(
                "SELECT id FROM projects WHERE path = ?1",
                [path.as_os_str().as_bytes()],
                |row| row.get(0).map(ProjectId),
            )
            .optional()?;
        Ok(found)
    }

    /// Whether exactly `path` was chosen as a project.
    pub fn is_project(&self, path: &Path) -> Result<bool, StoreError> {
        Ok(self.project_at(path)?.is_some())
    }

    /// The project chats bound to exactly `path`, by number.
    pub fn sessions_in(&self, path: &Path) -> Result<Vec<SessionId>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id FROM sessions WHERE folder_kind = 'project' AND folder_path = ?1
             ORDER BY id",
        )?;
        let rows = statement.query_map([path.as_os_str().as_bytes()], |row| {
            row.get(0).map(SessionId)
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Takes the chosen project with this number off the list. Its number is
    /// never given again.
    pub fn forget_project(&mut self, id: ProjectId) -> Result<(), StoreError> {
        self.conn
            .execute("DELETE FROM projects WHERE id = ?1", [id.0])?;
        Ok(())
    }

    /// Every chosen project, the one chosen first first.
    pub fn projects(&self) -> Result<Vec<(ProjectId, PathBuf)>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT id, path FROM projects ORDER BY id")?;
        let rows = statement.query_map([], |row| {
            let path: Vec<u8> = row.get(1)?;
            Ok((
                ProjectId(row.get(0)?),
                PathBuf::from(std::ffi::OsString::from_vec(path)),
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::testing::Scratch;

    fn store(scratch: &Scratch) -> Store {
        Store::open(&scratch.data().join(crate::store::file::FILE_NAME)).unwrap()
    }

    #[test]
    fn a_chosen_project_keeps_its_number_and_is_found_by_its_exact_path() {
        let scratch = Scratch::new("chosenprojects");
        let mut store = store(&scratch);
        let (app, site) = (Path::new("/work/app"), Path::new("/work/site"));
        assert_eq!(store.projects().unwrap(), []);
        assert!(!store.is_project(app).unwrap());

        let first = store.add_project(app).unwrap();
        let second = store.add_project(site).unwrap();
        assert_ne!(first, second);
        // Chosen again, it is the same project.
        assert_eq!(store.add_project(app).unwrap(), first);

        assert_eq!(store.project(first).unwrap(), Some(app.to_path_buf()));
        assert_eq!(store.project(ProjectId(second.0 + 1)).unwrap(), None);
        assert!(store.is_project(app).unwrap());
        assert_eq!(store.project_at(app).unwrap(), Some(first));
        assert_eq!(store.project_at(site).unwrap(), Some(second));
        // Not a folder in it, not the one above it, not a longer name.
        for other in ["/work/app/src", "/work", "/work/app2"] {
            assert!(!store.is_project(Path::new(other)).unwrap(), "{other}");
        }
        assert_eq!(
            store.projects().unwrap(),
            [(first, app.to_path_buf()), (second, site.to_path_buf())]
        );
    }

    #[test]
    fn a_forgotten_project_is_gone_and_its_number_is_not_given_again() {
        let scratch = Scratch::new("forgetprojects");
        let mut store = store(&scratch);
        let (app, site) = (Path::new("/work/app"), Path::new("/work/site"));
        let first = store.add_project(app).unwrap();
        let second = store.add_project(site).unwrap();

        store.forget_project(second).unwrap();
        assert_eq!(store.projects().unwrap(), [(first, app.to_path_buf())]);
        assert!(store.add_project(site).unwrap() > second);
    }

    #[test]
    fn the_sessions_of_a_folder_are_those_bound_to_exactly_it() {
        let scratch = Scratch::new("chosensessions");
        let mut store = store(&scratch);
        let mut session = |folder: Folder| store.create_session(&folder, "").unwrap();
        let project = |path: &str| Folder::Project(PathBuf::from(path));
        let one = session(project("/work/app"));
        session(project("/work/app/src"));
        session(project("/work"));
        // A Home session is in no project, also with the same path.
        session(Folder::Home(PathBuf::from("/work/app")));
        let two = session(project("/work/app"));

        assert_eq!(
            store.sessions_in(Path::new("/work/app")).unwrap(),
            [one, two]
        );
    }

    #[test]
    fn only_a_plain_absolute_path_is_kept() {
        let scratch = Scratch::new("chosenplain");
        let mut store = store(&scratch);
        for wrong in [
            "work/app",
            "/work/../etc",
            "/work/app/",
            "/work//app",
            "/work/./app",
        ] {
            let refused = store.add_project(Path::new(wrong));
            assert!(matches!(refused, Err(StoreError::BadFolder(_))), "{wrong}");
        }
        assert_eq!(store.projects().unwrap(), []);
    }
}
