//! The owner's yes to the cloud model, one per project folder, and which chats
//! are cloud (#253). Nothing in Rook asks or records a yes yet.

use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rusqlite::{OptionalExtension, params};

use super::{Folder, SessionId, Store, StoreError, now_ms};

impl Store {
    /// Records the owner's yes for the folder that is at `path` now.
    pub fn allow_cloud(&mut self, path: &Path) -> Result<(), StoreError> {
        Folder::Project(path.to_path_buf()).check()?;
        let (device, inode) = identity(path)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO cloud_allowed (path, device, inode, allowed_ms)
             VALUES (?1, ?2, ?3, ?4)",
            params![path.as_os_str().as_bytes(), device, inode, now_ms()],
        )?;
        Ok(())
    }

    /// Whether the folder now at `path` is the one the owner said yes to. Only
    /// `Ok(true)` allows: an error means not allowed.
    pub fn cloud_allowed(&self, path: &Path) -> Result<bool, StoreError> {
        let allowed = self
            .conn
            .query_row(
                "SELECT device, inode FROM cloud_allowed WHERE path = ?1",
                [path.as_os_str().as_bytes()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some(allowed) = allowed else {
            return Ok(false);
        };
        Ok(identity(path)? == allowed)
    }

    /// Removes the yes for `path`, whether or not the folder is still there.
    pub fn withdraw_cloud(&mut self, path: &Path) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM cloud_allowed WHERE path = ?1",
            [path.as_os_str().as_bytes()],
        )?;
        Ok(())
    }

    /// Makes a session a cloud chat, or a local one again. Messages added from
    /// then on are marked the same; earlier ones keep their mark. Returns false
    /// if there was no such session.
    pub fn set_session_cloud(&mut self, id: SessionId, cloud: bool) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE sessions SET cloud = ?2 WHERE id = ?1",
            params![id.0, cloud],
        )?;
        Ok(changed > 0)
    }
}

/// The device and inode of the folder at `path`. A link or a file there is not
/// a folder.
fn identity(path: &Path) -> Result<(i64, i64), StoreError> {
    let failed = |source| StoreError::Io {
        path: path.to_path_buf(),
        source,
    };
    let found = fs::symlink_metadata(path).map_err(failed)?;
    if !found.is_dir() {
        return Err(failed(io::ErrorKind::NotADirectory.into()));
    }
    // SQLite has no unsigned numbers; the bits are kept as they are.
    Ok((found.dev() as i64, found.ino() as i64))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    use super::*;
    use crate::policy::testing::Scratch;
    use crate::store::{Message, Role};

    fn open(scratch: &Scratch) -> Store {
        Store::open(&scratch.data().join(crate::store::file::FILE_NAME)).unwrap()
    }

    /// Moves the folder at `path` aside, so that another can take its place.
    fn move_aside(scratch: &Scratch, path: &Path) -> PathBuf {
        let aside = path.with_extension("moved");
        fs::rename(path, &aside).unwrap();
        scratch.adopt(&aside);
        aside
    }

    fn allowed(store: &Store, path: &Path) -> bool {
        store.cloud_allowed(path).unwrap()
    }

    #[test]
    fn a_yes_is_for_one_project_and_is_kept_until_withdrawn() {
        let scratch = Scratch::new("cloudyes");
        let (app, other) = (scratch.project(), scratch.home().join("other"));
        scratch.dir(&other);
        let mut store = open(&scratch);
        assert!(!allowed(&store, &app));

        store.allow_cloud(&app).unwrap();
        // A second yes is not a second row.
        store.allow_cloud(&app).unwrap();
        assert!(allowed(&store, &app));
        assert!(!allowed(&store, &other));
        assert!(!allowed(&store, app.parent().unwrap()));
        drop(store);

        let mut store = open(&scratch);
        assert!(allowed(&store, &app));
        store.allow_cloud(&other).unwrap();
        store.withdraw_cloud(&app).unwrap();
        assert!(!allowed(&store, &app));
        assert!(allowed(&store, &other));
        drop(store);
        assert!(!allowed(&open(&scratch), &app));
    }

    #[test]
    fn a_folder_replaced_at_the_same_path_is_not_allowed() {
        let scratch = Scratch::new("cloudreplaced");
        let app = scratch.project();
        let mut store = open(&scratch);
        store.allow_cloud(&app).unwrap();

        let aside = move_aside(&scratch, &app);
        scratch.dir(&app);
        assert!(!allowed(&store, &app));
        // A yes to the new folder is a yes to it alone.
        store.allow_cloud(&app).unwrap();
        assert!(allowed(&store, &app));
        // And the first one, put back, is not that one.
        fs::remove_dir(&app).unwrap();
        fs::rename(&aside, &app).unwrap();
        assert!(!allowed(&store, &app));
    }

    #[test]
    fn another_device_or_another_inode_is_not_allowed() {
        let scratch = Scratch::new("cloudidentity");
        let app = scratch.project();
        let mut store = open(&scratch);
        for column in ["device", "inode"] {
            store.allow_cloud(&app).unwrap();
            assert!(allowed(&store, &app));
            let change = format!("UPDATE cloud_allowed SET {column} = {column} + 1");
            store.conn.execute(&change, []).unwrap();
            assert!(!allowed(&store, &app), "{column}");
        }
    }

    #[test]
    fn only_a_folder_under_a_plain_path_gets_a_yes() {
        let scratch = Scratch::new("cloudfolder");
        let app = scratch.project();
        let mut store = open(&scratch);
        let link = app.with_extension("link");
        symlink(&app, &link).unwrap();
        scratch.adopt(&link);
        let file = app.with_extension("file");
        fs::write(&file, b"").unwrap();
        scratch.adopt(&file);
        for wrong in [&link, &file, &app.with_extension("gone")] {
            let refused = store.allow_cloud(wrong);
            assert!(matches!(refused, Err(StoreError::Io { .. })), "{wrong:?}");
        }
        let slashed = PathBuf::from(format!("{}/", app.display()));
        let refused = store.allow_cloud(&slashed);
        assert!(matches!(refused, Err(StoreError::BadFolder(_))));
        let count = "SELECT count(*) FROM cloud_allowed";
        let kept: i64 = store.conn.query_row(count, [], |row| row.get(0)).unwrap();
        assert_eq!(kept, 0);
    }

    #[test]
    fn a_folder_that_cannot_be_looked_at_is_not_allowed_and_can_be_withdrawn() {
        let scratch = Scratch::new("cloudgone");
        let app = scratch.project();
        let mut store = open(&scratch);
        store.allow_cloud(&app).unwrap();

        let aside = move_aside(&scratch, &app);
        let gone = store.cloud_allowed(&app);
        assert!(matches!(gone, Err(StoreError::Io { .. })), "{gone:?}");
        // A link to the very folder is not that folder at its path.
        symlink(&aside, &app).unwrap();
        let linked = store.cloud_allowed(&app);
        assert!(matches!(linked, Err(StoreError::Io { .. })), "{linked:?}");

        store.withdraw_cloud(&app).unwrap();
        assert!(!allowed(&store, &app));
    }

    #[test]
    fn a_read_error_never_allows() {
        let scratch = Scratch::new("cloudunread");
        let app = scratch.project();
        let mut store = open(&scratch);
        store.allow_cloud(&app).unwrap();
        store.conn.execute("DROP TABLE cloud_allowed", []).unwrap();
        let unread = store.cloud_allowed(&app);
        assert!(matches!(unread, Err(StoreError::Sqlite(_))), "{unread:?}");
    }

    #[test]
    fn a_message_is_cloud_if_its_chat_was_when_it_was_added() {
        let scratch = Scratch::new("cloudmarks");
        let folder = Folder::Project(scratch.project());
        let mut store = open(&scratch);
        let chat = store.create_session(&folder, "").unwrap();
        let other = store.create_session(&folder, "").unwrap();
        let is_cloud = |store: &Store, id| store.session(id).unwrap().unwrap().cloud;
        assert!(!is_cloud(&store, chat));
        store.add_message(chat, Role::User, "local", None).unwrap();

        assert!(store.set_session_cloud(chat, true).unwrap());
        assert!(!store.set_session_cloud(SessionId(99), true).unwrap());
        assert!(is_cloud(&store, chat) && !is_cloud(&store, other));
        let (asked, answer) = store.begin_answer(chat, Some("cloud")).unwrap();
        assert!(asked.unwrap().cloud && answer.cloud);
        store.add_message(other, Role::User, "other", None).unwrap();

        assert!(store.set_session_cloud(chat, false).unwrap());
        let (_, answer) = store.begin_answer(chat, None).unwrap();
        assert!(!answer.cloud);
        assert!(store.set_session_cloud(chat, true).unwrap());
        drop(store);

        let store = open(&scratch);
        assert!(is_cloud(&store, chat));
        let marks = |id| {
            let messages: Vec<Message> = store.messages(id).unwrap();
            messages.iter().map(|m| m.cloud).collect::<Vec<_>>()
        };
        assert_eq!(marks(chat), [false, true, true, false]);
        assert_eq!(marks(other), [false]);
    }

    /// Handing one out as new would send what is typed next to the cloud.
    #[test]
    fn a_cloud_chat_is_not_taken_again() {
        let scratch = Scratch::new("cloudunused");
        let folder = Folder::Project(scratch.project());
        let mut store = open(&scratch);
        let chat = store.create_session(&folder, "").unwrap();
        store.set_session_cloud(chat, true).unwrap();
        assert_eq!(store.take_unused(&folder, &[]).unwrap(), None);
        store.set_session_cloud(chat, false).unwrap();
        assert_eq!(store.take_unused(&folder, &[]).unwrap(), Some(chat));
    }
}
