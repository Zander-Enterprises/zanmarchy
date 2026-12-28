//! The owner's yes to the cloud model, one per project folder, and which chats
//! are cloud (#253). `chat::cloud` asks for the yes; no command reaches it yet.

use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{OptionalExtension, params};

use super::{Folder, SessionId, Store, StoreError, now_ms};

impl Store {
    /// Records the owner's yes for `path`, for the folder the owner was asked
    /// about: `seen` is its `identity` from then. Another one there now stays
    /// not allowed.
    pub fn allow_cloud(&mut self, path: &Path, seen: (i64, i64)) -> Result<(), StoreError> {
        Folder::Project(path.to_path_buf()).check()?;
        let (inode, born_ns) = seen;
        self.conn.execute(
            "INSERT OR REPLACE INTO cloud_allowed (path, inode, born_ns, allowed_ms)
             VALUES (?1, ?2, ?3, ?4)",
            params![path.as_os_str().as_bytes(), inode, born_ns, now_ms()],
        )?;
        Ok(())
    }

    /// Whether the folder now at `path` is the one the owner said yes to. Only
    /// `Ok(true)` allows: an error means not allowed.
    pub fn cloud_allowed(&self, path: &Path) -> Result<bool, StoreError> {
        let allowed = self
            .conn
            .query_row(
                "SELECT inode, born_ns FROM cloud_allowed WHERE path = ?1",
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
    /// Returns false if none was kept under that very path.
    pub fn withdraw_cloud(&mut self, path: &Path) -> Result<bool, StoreError> {
        let removed = self.conn.execute(
            "DELETE FROM cloud_allowed WHERE path = ?1",
            [path.as_os_str().as_bytes()],
        )?;
        Ok(removed > 0)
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

/// The inode and birth time of the folder at `path`. A link or a file there is
/// not a folder.
pub(crate) fn identity(path: &Path) -> Result<(i64, i64), StoreError> {
    let failed = |source| StoreError::Io {
        path: path.to_path_buf(),
        source,
    };
    let found = fs::symlink_metadata(path).map_err(failed)?;
    if !found.is_dir() {
        return Err(failed(io::ErrorKind::NotADirectory.into()));
    }
    let born = born_ns(found.created()).map_err(failed)?;
    // SQLite has no unsigned numbers; the bits are kept as they are.
    Ok((found.ino() as i64, born))
}

/// A birth time as nanoseconds since 1970. Without one a new folder that got an
/// old inode could pass for the old folder, so there is no identity.
fn born_ns(created: io::Result<SystemTime>) -> io::Result<i64> {
    let since = created?
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    i64::try_from(since.as_nanos()).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;
    use std::time::Duration;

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

    /// A yes to the folder that is at `path` now.
    fn allow(store: &mut Store, path: &Path) -> Result<(), StoreError> {
        store.allow_cloud(path, identity(path)?)
    }

    fn allowed(store: &Store, path: &Path) -> bool {
        store.cloud_allowed(path).unwrap()
    }

    #[test]
    fn a_yes_is_for_one_project_and_is_kept_until_withdrawn() {
        let scratch = Scratch::new("cloudyes");
        // A name that is not UTF-8 is kept as it is.
        let other = scratch.home().join(OsStr::from_bytes(b"other\xff"));
        let app = scratch.project();
        scratch.dir(&other);
        let mut store = open(&scratch);
        assert!(!allowed(&store, &app));

        allow(&mut store, &app).unwrap();
        // A second yes is not a second row.
        allow(&mut store, &app).unwrap();
        assert!(allowed(&store, &app));
        assert!(!allowed(&store, &other));
        assert!(!allowed(&store, app.parent().unwrap()));
        drop(store);

        let mut store = open(&scratch);
        assert!(allowed(&store, &app));
        allow(&mut store, &other).unwrap();
        assert!(store.withdraw_cloud(&app).unwrap());
        assert!(!store.withdraw_cloud(&app).unwrap());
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
        let seen = identity(&app).unwrap();
        allow(&mut store, &app).unwrap();

        let aside = move_aside(&scratch, &app);
        scratch.dir(&app);
        assert!(!allowed(&store, &app));
        // A yes asked about the folder that was there is none for this one.
        store.allow_cloud(&app, seen).unwrap();
        assert!(!allowed(&store, &app));
        // A yes to the new folder is a yes to it alone.
        allow(&mut store, &app).unwrap();
        assert!(allowed(&store, &app));
        // And the first one, put back, is not that one.
        fs::remove_dir(&app).unwrap();
        fs::rename(&aside, &app).unwrap();
        assert!(!allowed(&store, &app));
    }

    #[test]
    fn another_inode_or_another_birth_time_is_not_allowed() {
        let scratch = Scratch::new("cloudidentity");
        let app = scratch.project();
        let mut store = open(&scratch);
        for column in ["inode", "born_ns"] {
            allow(&mut store, &app).unwrap();
            assert!(allowed(&store, &app));
            let change = format!("UPDATE cloud_allowed SET {column} = {column} + 1");
            store.conn.execute(&change, []).unwrap();
            assert!(!allowed(&store, &app), "{column}");
        }
    }

    /// The device number can change when a drive is mounted again.
    #[test]
    fn the_record_holds_no_device_number() {
        let scratch = Scratch::new("cloudcolumns");
        let store = open(&scratch);
        let sql = "SELECT group_concat(name, ' ') FROM pragma_table_info('cloud_allowed')";
        let columns: String = store.conn.query_row(sql, [], |row| row.get(0)).unwrap();
        assert_eq!(columns, "path inode born_ns allowed_ms");
    }

    #[test]
    fn a_folder_with_no_usable_birth_time_is_not_allowed() {
        let missing = born_ns(Err(io::ErrorKind::Unsupported.into()));
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::Unsupported);
        assert!(born_ns(Ok(UNIX_EPOCH - Duration::from_secs(1))).is_err());
        // Past what the store's numbers hold, in the year 2262.
        assert!(born_ns(Ok(UNIX_EPOCH + Duration::from_secs(10_000_000_000))).is_err());
        assert_eq!(
            born_ns(Ok(UNIX_EPOCH + Duration::from_nanos(7))).unwrap(),
            7
        );

        // The kernel's own folders have no birth time.
        let scratch = Scratch::new("cloudunborn");
        let refused = allow(&mut open(&scratch), Path::new("/proc/sys"));
        assert!(
            matches!(&refused, Err(StoreError::Io { source, .. })
                if source.kind() == io::ErrorKind::Unsupported),
            "{refused:?}"
        );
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
            let refused = allow(&mut store, wrong);
            assert!(matches!(refused, Err(StoreError::Io { .. })), "{wrong:?}");
        }
        let slashed = PathBuf::from(format!("{}/", app.display()));
        let refused = allow(&mut store, &slashed);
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
        allow(&mut store, &app).unwrap();

        let aside = move_aside(&scratch, &app);
        let gone = store.cloud_allowed(&app);
        assert!(matches!(gone, Err(StoreError::Io { .. })), "{gone:?}");
        // A link to the very folder is not that folder at its path.
        symlink(&aside, &app).unwrap();
        let linked = store.cloud_allowed(&app);
        assert!(matches!(linked, Err(StoreError::Io { .. })), "{linked:?}");

        assert!(store.withdraw_cloud(&app).unwrap());
        assert!(!allowed(&store, &app));
    }

    #[test]
    fn a_read_error_never_allows() {
        let scratch = Scratch::new("cloudunread");
        let app = scratch.project();
        let mut store = open(&scratch);
        allow(&mut store, &app).unwrap();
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
