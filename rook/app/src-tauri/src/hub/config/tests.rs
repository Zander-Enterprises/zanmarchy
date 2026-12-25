//! Tests for the hub's files, each in a fake home of its own. They start no
//! process and reach no network.

use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::hub::apps::{App, Icon, MAX_NAME, is_id, is_sound};
use crate::policy::testing::Scratch;

pub(crate) const SERVER: &str = "https://hub.example.invalid";
pub(crate) const TOKEN: &str = "made-up-token-123";
const LIBRARY: &str = "https://hub.example.invalid:8450/library/#lang=eng";

/// A fake home. At the end it removes what the hub wrote there; `Scratch`
/// removes the rest.
pub(crate) struct Home(pub(crate) Scratch);

impl Home {
    pub(crate) fn new() -> Home {
        Home(Scratch::new("hub"))
    }

    fn files(&self) -> Files {
        Files::find(self.0.var(&[])).unwrap()
    }

    fn parent(&self) -> PathBuf {
        self.0.home().join(PRIVATE_FOLDER)
    }

    pub(crate) fn hub(&self) -> PathBuf {
        self.parent().join(FOLDER)
    }

    fn connection(&self) -> PathBuf {
        self.hub().join(CONNECTION)
    }

    fn switch(&self) -> PathBuf {
        self.0.data().join(SWITCH)
    }

    /// Writes a file in the hub's folder as the owner would, at 0600.
    pub(crate) fn put(&self, name: &str, text: &str) {
        self.0.dir(&self.hub());
        set_mode(&self.parent(), 0o700);
        set_mode(&self.hub(), 0o700);
        let path = self.hub().join(name);
        self.0.file(&path, text);
        set_mode(&path, 0o600);
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.connection());
        let _ = fs::remove_file(file::next_to(&self.connection()));
        let _ = fs::remove_file(self.hub().join(APPS));
        let _ = fs::remove_file(self.switch());
        let home = self.0.home();
        for folder in [
            self.hub(),
            self.parent(),
            home.join(".config"),
            self.0.data(),
            home.join(".local/share"),
            home.join(".local"),
        ] {
            // Only an empty folder goes.
            let _ = fs::remove_dir(folder);
        }
    }
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().mode() & 0o7777
}

/// A connected home.
fn connected() -> (Home, Files) {
    let home = Home::new();
    let files = home.files();
    files.connect(SERVER, Some(TOKEN.into())).unwrap();
    (home, files)
}

fn names(apps: &[App]) -> Vec<&str> {
    apps.iter().map(|app| app.name.as_str()).collect()
}

#[test]
fn it_is_off_by_default_and_then_looks_at_nothing() {
    let home = Home::new();
    let files = home.files();
    let off = Some(HubError::NotConnected);
    // With no folder at all.
    assert!(!files.is_connected());
    assert_eq!(files.connection().err(), off);
    assert_eq!(files.apps().err(), off);
    assert!(!home.parent().exists() && !home.switch().exists());

    // With a folder that would be refused, and files that would not parse.
    home.put(CONNECTION, "not json");
    home.put(APPS, "not json");
    set_mode(&home.hub(), 0o755);
    assert!(!files.is_connected());
    assert_eq!(files.connection().err(), off);
    assert_eq!(files.apps().err(), off);
}

#[test]
fn connecting_writes_private_files_and_reads_them_back() {
    let home = Home::new();
    let files = home.files();
    files
        .connect(&format!("  {SERVER}  "), Some(TOKEN.into()))
        .unwrap();
    assert!(files.is_connected());
    assert_eq!(mode(&home.parent()), 0o700);
    assert_eq!(mode(&home.hub()), 0o700);
    assert_eq!(mode(&home.connection()), 0o600);
    assert_eq!(mode(&home.switch()), 0o600);
    assert!(!file::next_to(&home.connection()).exists());
    let connection = files.connection().unwrap();
    assert_eq!(connection.server.as_str(), "https://hub.example.invalid/");
    assert_eq!(connection.token.as_deref(), Some(TOKEN));

    // The token is optional, and a blank one is none.
    for token in [None, Some("  ".to_string())] {
        files.connect(SERVER, token).unwrap();
        assert!(files.connection().unwrap().token.is_none());
    }
}

#[test]
fn a_bad_address_or_token_connects_nothing() {
    let home = Home::new();
    let files = home.files();
    let with_password = format!("https://name:secret@{}", "hub.example.invalid");
    for address in [
        "",
        "hub.example.invalid",
        "/jellyfin/",
        "ftp://hub.example.invalid",
        "https://hub.example.invalid/base/",
        with_password.as_str(),
    ] {
        let result = files.connect(address, None);
        assert_eq!(result, Err(HubError::BadServerAddress), "{address}");
    }
    for token in ["two words", "line\nbreak", "é"] {
        let result = files.connect(SERVER, Some(token.into()));
        assert_eq!(result, Err(HubError::BadToken), "{token:?}");
    }
    assert!(!files.is_connected() && !home.parent().exists());
}

#[test]
fn a_looser_mode_is_refused_and_left_as_it_is() {
    let (home, files) = connected();
    let open = |item| HubError::Unsafe(item, Fault::Open);

    set_mode(&home.hub(), 0o750);
    let folder = Some(open(Item::Folder));
    assert_eq!(files.connection().err(), folder);
    assert_eq!(files.apps().err(), folder);
    assert_eq!(files.connect(SERVER, None).err(), folder);
    assert_eq!(mode(&home.hub()), 0o750);
    set_mode(&home.hub(), 0o700);

    let before = fs::read_to_string(home.connection()).unwrap();
    set_mode(&home.connection(), 0o640);
    let connection = Some(open(Item::Connection));
    assert_eq!(files.connection().err(), connection);
    assert_eq!(files.connect(SERVER, None).err(), connection);
    assert_eq!(mode(&home.connection()), 0o640);
    assert_eq!(fs::read_to_string(home.connection()).unwrap(), before);
    set_mode(&home.connection(), 0o600);

    home.put(APPS, "[]");
    set_mode(&home.hub().join(APPS), 0o604);
    assert_eq!(files.apps().err(), Some(open(Item::Apps)));
    assert_eq!(
        files.add_app("Shelf", Icon::Books, "").err(),
        Some(open(Item::Apps))
    );
}

#[test]
fn a_link_or_another_kind_of_file_is_refused() {
    let (home, files) = connected();
    let elsewhere = home.0.root.join("elsewhere.json");
    home.0.file(&elsewhere, "kept");
    set_mode(&elsewhere, 0o600);
    fs::remove_file(home.connection()).unwrap();
    home.0.link(&elsewhere, &home.connection());
    let linked = Some(HubError::Unsafe(Item::Connection, Fault::Link));
    assert_eq!(files.connection().err(), linked);
    assert_eq!(files.connect(SERVER, None).err(), linked);
    assert_eq!(fs::read_to_string(&elsewhere).unwrap(), "kept");

    home.0.dir(&home.hub().join(APPS));
    let folder = Some(HubError::Unsafe(Item::Apps, Fault::WrongKind));
    assert_eq!(files.apps().err(), folder);
}

#[test]
fn a_linked_hub_folder_or_a_file_in_its_place_is_refused() {
    let home = Home::new();
    let files = home.files();
    let target = home.0.root.join("target");
    home.0.dir(&target);
    set_mode(&target, 0o700);
    home.0.link(&target, &home.hub());
    let linked = Err(HubError::Unsafe(Item::Folder, Fault::Link));
    assert_eq!(files.connect(SERVER, Some(TOKEN.into())), linked);
    // A first connect that could not write goes back to off.
    assert!(!files.is_connected() && !home.switch().exists());
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);

    let home = Home::new();
    home.0.file(&home.hub(), "");
    let wrong = Err(HubError::Unsafe(Item::Folder, Fault::WrongKind));
    assert_eq!(home.files().connect(SERVER, None), wrong);
}

#[test]
fn a_folder_above_that_cannot_be_trusted_is_refused() {
    // Others could swap the hub's folder.
    let home = Home::new();
    home.0.dir(&home.parent());
    set_mode(&home.parent(), 0o770);
    let writable = Err(HubError::Unsafe(Item::Parent, Fault::Writable));
    assert_eq!(home.files().connect(SERVER, None), writable);
    assert!(!home.switch().exists() && !home.hub().exists());

    // A file where a folder should be: the system's own refusal.
    let home = Home::new();
    home.0.file(&home.0.home().join(".config"), "");
    let io = Err(HubError::Io(Item::Parent, ErrorKind::NotADirectory));
    assert_eq!(home.files().connect(SERVER, None), io);
}

#[test]
fn a_folder_above_may_be_read_by_others_but_not_written() {
    // As an ordinary folder is, or as tight as the owner likes.
    for mode in [0o700, 0o750, 0o705, 0o755] {
        let (home, files) = connected();
        set_mode(&home.parent(), mode);
        assert!(files.connection().is_ok(), "{mode:o}");
        assert_eq!(files.connect(SERVER, None), Ok(()), "{mode:o}");
    }
    // By the group alone, by others alone, and by both.
    for mode in [0o720, 0o702, 0o775, 0o757, 0o777] {
        let (home, files) = connected();
        set_mode(&home.parent(), mode);
        let writable = Some(HubError::Unsafe(Item::Parent, Fault::Writable));
        assert_eq!(files.connection().err(), writable, "{mode:o}");
        assert_eq!(files.apps().err(), writable, "{mode:o}");
        assert_eq!(files.add_app("Shelf", Icon::Books, "").err(), writable);
        assert_eq!(files.connect(SERVER, None).err(), writable, "{mode:o}");
        // A server connected before stays on, with what it had.
        assert!(files.is_connected());
        let kept = fs::read_to_string(home.connection()).unwrap();
        assert!(kept.contains(TOKEN), "{mode:o}");
    }
}

/// A connected home whose folder above the hub's others can write to.
fn connected_below_a_writable_folder() -> (Home, Files) {
    let (home, files) = connected();
    set_mode(&home.parent(), 0o777);
    (home, files)
}

#[test]
fn disconnecting_still_deletes_below_a_folder_others_can_write_to() {
    let (home, files) = connected_below_a_writable_folder();
    let left_over = file::next_to(&home.connection());
    home.0.file(&left_over, TOKEN);
    home.put(APPS, "[]");
    set_mode(&home.parent(), 0o777);
    files.disconnect().unwrap();
    assert!(!files.is_connected());
    assert!(!home.connection().exists() && !left_over.exists());
    assert!(home.hub().join(APPS).exists());

    // Also from a hub folder that is open to others itself.
    let (home, files) = connected_below_a_writable_folder();
    set_mode(&home.hub(), 0o755);
    files.disconnect().unwrap();
    assert!(!files.is_connected() && !home.connection().exists());

    // And when there is no hub folder to delete from.
    let (home, files) = connected_below_a_writable_folder();
    fs::remove_file(home.connection()).unwrap();
    fs::remove_dir(home.hub()).unwrap();
    files.disconnect().unwrap();
    assert!(!files.is_connected());
}

#[test]
fn disconnecting_below_a_writable_folder_removes_a_linked_connection() {
    let (home, files) = connected_below_a_writable_folder();
    let target = home.0.root.join("moved.json");
    fs::rename(home.connection(), &target).unwrap();
    home.0.link(&target, &home.connection());

    assert_eq!(files.disconnect(), Err(HubError::LinkRemoved));
    assert!(!files.is_connected());
    assert!(fs::symlink_metadata(home.connection()).is_err());
    assert!(fs::read_to_string(&target).unwrap().contains(TOKEN));
    fs::remove_file(&target).unwrap();
}

#[test]
fn disconnecting_below_a_writable_folder_leaves_a_linked_hub_folder_alone() {
    let (home, files) = connected_below_a_writable_folder();
    let moved = home.0.root.join("moved");
    fs::rename(home.hub(), &moved).unwrap();
    home.0.link(&moved, &home.hub());

    let left = Err(HubError::FolderLeft(Item::Folder, Fault::Link));
    assert_eq!(files.disconnect(), left);
    assert!(!files.is_connected());
    assert!(moved.join(CONNECTION).exists());
    // Neither `Home` nor `Scratch` knows the moved folder.
    fs::remove_file(moved.join(CONNECTION)).unwrap();
    fs::remove_file(home.hub()).unwrap();
    fs::remove_dir(&moved).unwrap();
}

#[test]
fn disconnecting_stays_on_when_a_writable_folder_above_cannot_be_searched() {
    let (home, files) = connected();
    // The group may write, and the owner can't look inside.
    set_mode(&home.parent(), 0o620);
    let unseen = Err(HubError::Io(Item::Folder, ErrorKind::PermissionDenied));
    assert_eq!(files.disconnect(), unseen);
    assert!(files.is_connected());
    set_mode(&home.parent(), 0o700);
}

#[test]
fn a_linked_folder_above_is_not_read_or_written_through() {
    let linked = HubError::Unsafe(Item::Parent, Fault::Link);

    // A first connect makes nothing where the link leads.
    let home = Home::new();
    let target = home.0.root.join("target");
    home.0.dir(&target);
    set_mode(&target, 0o700);
    home.0.dir(&home.0.home().join(".config"));
    home.0.link(&target, &home.parent());
    let files = home.files();
    assert_eq!(files.connect(SERVER, Some(TOKEN.into())), Err(linked));
    assert!(!files.is_connected() && !home.switch().exists());
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);

    // Nor is a connection that is already there read or replaced.
    let (home, files) = connected();
    let moved = home.0.root.join("moved");
    fs::rename(home.parent(), &moved).unwrap();
    home.0.link(&moved, &home.parent());
    assert_eq!(files.connection().err(), Some(linked));
    assert_eq!(files.connect(SERVER, None), Err(linked));
    let kept = moved.join(FOLDER).join(CONNECTION);
    assert!(fs::read_to_string(&kept).unwrap().contains(TOKEN));
    remove_moved(&home, &moved);
}

/// Removes a linked folder above and what it led to, which neither `Home` nor
/// `Scratch` knows.
fn remove_moved(home: &Home, moved: &Path) {
    fs::remove_file(moved.join(FOLDER).join(CONNECTION)).unwrap();
    fs::remove_dir(moved.join(FOLDER)).unwrap();
    fs::remove_dir(moved).unwrap();
    fs::remove_file(home.parent()).unwrap();
}

/// A disconnect when the folder above is a link, to a folder that is there or
/// to none. Either way nothing was deleted, and it says so.
fn disconnect_with_a_linked_folder_above(target_is_there: bool) {
    let (home, files) = connected();
    let moved = home.0.root.join("moved");
    fs::rename(home.parent(), &moved).unwrap();
    let target = home.0.root.join("target");
    home.0.link(
        if target_is_there { &moved } else { &target },
        &home.parent(),
    );

    let left = HubError::FolderLeft(Item::Parent, Fault::Link);
    assert_eq!(files.disconnect(), Err(left));
    assert!(left.to_string().contains("still on disk"), "{left}");
    assert!(!files.is_connected());
    assert!(moved.join(FOLDER).join(CONNECTION).exists());
    remove_moved(&home, &moved);
}

#[test]
fn disconnecting_says_what_a_linked_folder_above_keeps() {
    disconnect_with_a_linked_folder_above(true);
}

#[test]
fn disconnecting_says_so_when_a_linked_folder_above_leads_nowhere() {
    disconnect_with_a_linked_folder_above(false);
}

#[test]
fn the_switch_counts_only_as_the_owners_private_file() {
    let (home, files) = connected();
    set_mode(&home.switch(), 0o644);
    assert!(!files.is_connected());
    fs::remove_file(home.switch()).unwrap();

    let elsewhere = home.0.root.join("switch");
    home.0.file(&elsewhere, "");
    set_mode(&elsewhere, 0o600);
    home.0.link(&elsewhere, &home.switch());
    assert!(!files.is_connected());
    let refused = Err(HubError::Unsafe(Item::Switch, Fault::Unfit));
    assert_eq!(files.connect(SERVER, None), refused);
}

#[test]
fn a_switch_that_cannot_be_made_leaves_no_token() {
    // Others can write to Rook's data folder, so the store's code refuses it.
    let unfit = Err(HubError::Unsafe(Item::Switch, Fault::Unfit));
    let home = Home::new();
    home.0.dir(&home.0.data());
    set_mode(&home.0.data(), 0o770);
    let files = home.files();
    assert_eq!(files.connect(SERVER, Some(TOKEN.into())), unfit);
    assert!(!files.is_connected() && !home.parent().exists());

    // A server connected before stays on, as it was.
    let (home, files) = connected();
    set_mode(&home.0.data(), 0o770);
    assert_eq!(files.connect("https://other.example.invalid", None), unfit);
    let kept = files.connection().unwrap();
    assert_eq!(kept.server.as_str(), "https://hub.example.invalid/");
    assert_eq!(kept.token.as_deref(), Some(TOKEN));
    set_mode(&home.0.data(), 0o700);
}

/// Has every write to the hub's folder refused: it is open to others.
fn open_the_hub_folder(home: &Home) {
    home.0.dir(&home.hub());
    set_mode(&home.parent(), 0o700);
    set_mode(&home.hub(), 0o755);
}

#[test]
fn a_failed_connect_takes_back_only_a_switch_that_it_made() {
    let refused = Err(HubError::Unsafe(Item::Folder, Fault::Open));
    let other = "https://other.example.invalid";

    // There was none: it goes again.
    let home = Home::new();
    open_the_hub_folder(&home);
    assert_eq!(home.files().connect(SERVER, Some(TOKEN.into())), refused);
    assert!(!home.switch().exists() && !home.connection().exists());

    // It was on: it stays on.
    let (home, files) = connected();
    open_the_hub_folder(&home);
    assert_eq!(files.connect(other, None), refused);
    assert!(files.is_connected());

    // It was there but open to others: the saved token is not left behind
    // "off". The switch is now the owner's alone, so it shows as on.
    let (home, files) = connected();
    open_the_hub_folder(&home);
    set_mode(&home.switch(), 0o644);
    assert!(!files.is_connected());
    assert_eq!(files.connect(other, None), refused);
    assert!(files.is_connected());
    assert_eq!(mode(&home.switch()), 0o600);
    let kept = fs::read_to_string(home.connection()).unwrap();
    assert!(kept.contains(TOKEN));
    files.disconnect().unwrap();
    assert!(!files.is_connected() && !home.connection().exists());

    // It was there as a link: left as it is, and the status says why.
    let (home, files) = connected();
    let elsewhere = home.0.root.join("switch");
    home.0.file(&elsewhere, "");
    fs::remove_file(home.switch()).unwrap();
    home.0.link(&elsewhere, &home.switch());
    open_the_hub_folder(&home);
    let unfit = Err(HubError::Unsafe(Item::Switch, Fault::Unfit));
    assert_eq!(files.connect(other, None), unfit);
    let linked = Err(HubError::Unsafe(Item::Switch, Fault::Link));
    assert_eq!(files.switched_on(), linked);
}

#[test]
fn a_new_switch_that_cannot_be_taken_back_is_reported() {
    let (home, files) = connected();
    let data = home.switch().parent().unwrap().to_path_buf();
    set_mode(&data, 0o500);
    let taken_back = files.take_back_switch();
    set_mode(&data, 0o700);
    let denied = Err(HubError::Io(Item::Switch, ErrorKind::PermissionDenied));
    assert_eq!(taken_back, denied);
    assert!(files.is_connected());
}

#[test]
fn the_switch_is_in_rooks_data_folder() {
    let switch = |data: Option<&str>| {
        let var = |name: &str| match name {
            "HOME" => Some(OsString::from("/h")),
            "XDG_DATA_HOME" => data.map(OsString::from),
            _ => None,
        };
        Files::find(var).unwrap().switch().to_path_buf()
    };
    assert_eq!(switch(Some("/data")), Path::new("/data/rook/hub-connected"));
    assert_eq!(
        switch(None),
        Path::new("/h/.local/share/rook/hub-connected")
    );
}

#[test]
fn each_thing_that_can_be_wrong_with_a_file_is_told_apart() {
    let home = Home::new();
    let me = file::uid();
    let path = home.0.root.join("plain");
    home.0.file(&path, "");
    let link = home.0.root.join("link");
    home.0.link(&path, &link);
    let of =
        |path: &Path, is_folder, me| fault(&fs::symlink_metadata(path).unwrap(), is_folder, me);

    set_mode(&path, 0o600);
    assert_eq!(of(&path, false, me), None);
    assert_eq!(of(&path, false, me + 1), Some(Fault::NotYours));
    assert_eq!(of(&path, true, me), Some(Fault::WrongKind));
    assert_eq!(of(&link, false, me), Some(Fault::Link));
    for open in [0o640, 0o620, 0o610, 0o604, 0o602, 0o601] {
        set_mode(&path, open);
        assert_eq!(of(&path, false, me), Some(Fault::Open), "{open:o}");
    }
    set_mode(&home.0.root, 0o700);
    assert_eq!(of(&home.0.root, true, me), None);
    assert_eq!(of(&home.0.root, false, me), Some(Fault::WrongKind));

    // The folder above the hub's: the same, but for who may look into it.
    let above = |path: &Path, me| parent_fault(&fs::symlink_metadata(path).unwrap(), me);
    assert_eq!(above(&link, me), Some(Fault::Link));
    assert_eq!(above(&path, me), Some(Fault::WrongKind));
    assert_eq!(above(&home.0.root, me), None);
    set_mode(&home.0.root, 0o755);
    assert_eq!(above(&home.0.root, me), None);
    assert_eq!(above(&home.0.root, me + 1), Some(Fault::NotYours));
    set_mode(&home.0.root, 0o722);
    assert_eq!(above(&home.0.root, me), Some(Fault::Writable));
    assert_eq!(above(&home.0.root, me + 1), Some(Fault::NotYours));
    set_mode(&home.0.root, 0o700);
}

#[test]
fn a_damaged_connection_file_is_refused_without_repeating_it() {
    let (home, files) = connected();
    let damaged = HubError::Damaged(Item::Connection);
    for (text, expected) in [
        (TOKEN.to_string(), damaged),
        (json!({ "token": TOKEN }).to_string(), damaged),
        (json!({ "address": 5, "token": TOKEN }).to_string(), damaged),
        (
            json!({ "address": SERVER, "token": 5 }).to_string(),
            damaged,
        ),
        (
            json!({ "address": "nowhere", "token": TOKEN }).to_string(),
            HubError::BadServerAddress,
        ),
        (
            json!({ "address": SERVER, "token": format!("{TOKEN} 2") }).to_string(),
            HubError::BadToken,
        ),
    ] {
        home.put(CONNECTION, &text);
        let error = files.connection().err().unwrap();
        assert_eq!(error, expected, "{text}");
        assert!(!error.to_string().contains(TOKEN), "{error}");
    }
    fs::remove_file(home.connection()).unwrap();
    assert_eq!(files.connection().err(), Some(HubError::Missing));
}

#[test]
fn a_file_too_large_is_neither_read_nor_written() {
    let (home, files) = connected();
    let long = "a".repeat(MAX_BYTES as usize);
    let large = Err(HubError::TooLarge(Item::Connection));
    assert_eq!(files.connect(SERVER, Some(long)), large);
    assert_eq!(files.connection().unwrap().token.as_deref(), Some(TOKEN));

    home.put(CONNECTION, &" ".repeat(MAX_BYTES as usize + 1));
    assert_eq!(
        files.connection().err(),
        Some(HubError::TooLarge(Item::Connection))
    );
}

#[test]
fn the_list_starts_as_six_apps_with_no_address() {
    let (home, files) = connected();
    let apps = files.apps().unwrap();
    let six = ["Notes", "Mail", "Git", "Photos", "Books", "Passwords"];
    assert_eq!(names(&apps), six);
    let icons: Vec<Icon> = apps.iter().map(|app| app.icon).collect();
    let own = [
        Icon::Notes,
        Icon::Mail,
        Icon::Git,
        Icon::Photos,
        Icon::Books,
        Icon::Passwords,
    ];
    assert_eq!(icons, own);
    assert!(apps.iter().all(|app| app.address.is_empty()));
    assert!(is_sound(&apps));
    // Nothing is written until the owner changes the list.
    assert!(!home.hub().join(APPS).exists());
}

#[test]
fn apps_can_be_added_changed_and_removed() {
    let (home, files) = connected();
    let id = files.add_app(" Library ", Icon::Books, LIBRARY).unwrap();
    let other = files.add_app("Library", Icon::Books, "").unwrap();
    assert!(id != other && is_id(&id) && id.starts_with("app-"));
    assert_eq!(mode(&home.hub().join(APPS)), 0o600);
    let found = |id: &str| files.apps().unwrap().into_iter().find(|app| app.id == id);

    // It sits beside Books, with the same icon, and keeps its address whole.
    let library = found(&id).unwrap();
    assert_eq!(library.name, "Library");
    assert_eq!(library.icon, Icon::Books);
    assert_eq!(library.address, LIBRARY);
    assert!(found("books").is_some());

    files.edit_app(&id, "Shelf", None).unwrap();
    assert_eq!(found(&id).unwrap().address, LIBRARY);
    files.edit_app(&id, "Shelf", Some(" /shelf/ ")).unwrap();
    assert_eq!(found(&id).unwrap().address, "/shelf/");
    files.edit_app(&id, "Shelf", Some("")).unwrap();
    assert!(found(&id).unwrap().address.is_empty());

    files.remove_app("books").unwrap();
    assert!(found("books").is_none() && found(&id).is_some());
}

#[test]
fn an_added_app_may_use_any_icon() {
    let (_home, files) = connected();
    let icons = [
        "notes",
        "mail",
        "git",
        "photos",
        "books",
        "passwords",
        "shelf",
        "globe",
        "drives",
        "server",
    ];
    for name in icons {
        let icon: Icon = serde_json::from_value(json!(name)).unwrap();
        files.add_app("Extra", icon, "").unwrap();
    }
    let apps = files.apps().unwrap();
    let kept: Vec<_> = apps[6..].iter().map(|app| json!(app.icon)).collect();
    assert_eq!(kept, icons.map(|name| json!(name)));
}

#[test]
fn a_list_that_is_not_text_is_refused() {
    let (home, files) = connected();
    home.put(APPS, "");
    fs::write(home.hub().join(APPS), [0xff, 0xfe]).unwrap();
    let invalid = Some(HubError::Io(Item::Apps, ErrorKind::InvalidData));
    assert_eq!(files.apps().err(), invalid);
}

#[test]
fn a_refused_change_leaves_the_list_as_it_was() {
    let (home, files) = connected();
    files.add_app("Library", Icon::Books, LIBRARY).unwrap();
    let before = fs::read_to_string(home.hub().join(APPS)).unwrap();

    let elsewhere = "https://library.example.invalid/";
    let bad = Err(HubError::BadAddress);
    assert_eq!(files.add_app("a", Icon::Git, elsewhere).map(drop), bad);
    assert_eq!(files.edit_app("notes", "Notes", Some(elsewhere)), bad);
    let long = "a".repeat(MAX_NAME + 1);
    for name in ["", "  ", "two\nlines", long.as_str()] {
        let refused = Err(HubError::BadName);
        assert_eq!(files.add_app(name, Icon::Git, "").map(drop), refused);
        assert_eq!(files.edit_app("notes", name, None), refused);
    }
    let unknown = Err(HubError::NoSuchApp);
    assert_eq!(files.edit_app("nope", "a", None), unknown);
    assert_eq!(files.remove_app("nope"), unknown);
    assert_eq!(fs::read_to_string(home.hub().join(APPS)).unwrap(), before);
}

#[test]
fn a_hand_edited_list_is_checked() {
    let (home, files) = connected();
    let app = |id: &str, name: &str| json!({ "id": id, "name": name, "icon": "git" });

    // The address may be left out.
    home.put(APPS, &json!([app("my-app-2", "Mine")]).to_string());
    assert!(files.apps().unwrap()[0].address.is_empty());

    let long = "a".repeat(MAX_NAME + 1);
    for text in [
        "not json".to_string(),
        json!([app("", "a")]).to_string(),
        json!([app("../up", "a")]).to_string(),
        json!([app("Upper", "a")]).to_string(),
        json!([app(&long, "a")]).to_string(),
        json!([app("a", "")]).to_string(),
        json!([app("a", "one"), app("a", "two")]).to_string(),
        json!([{ "id": "a", "name": "a", "icon": "rocket" }]).to_string(),
    ] {
        home.put(APPS, &text);
        let damaged = Some(HubError::Damaged(Item::Apps));
        assert_eq!(files.apps().err(), damaged, "{text}");
    }
}

#[test]
fn disconnecting_deletes_the_address_and_token_and_keeps_the_list() {
    let (home, files) = connected();
    files.add_app("Library", Icon::Books, LIBRARY).unwrap();
    let left_over = file::next_to(&home.connection());
    home.0.file(&left_over, TOKEN);

    files.disconnect().unwrap();
    assert!(!files.is_connected() && !home.switch().exists());
    assert!(!home.connection().exists() && !left_over.exists());
    assert!(home.hub().join(APPS).exists());
    assert_eq!(files.connection().err(), Some(HubError::NotConnected));
    // Again, and with nothing to delete.
    files.disconnect().unwrap();
    Home::new().files().disconnect().unwrap();
}

#[test]
fn disconnecting_still_deletes_from_a_folder_open_to_others() {
    let (home, files) = connected();
    set_mode(&home.hub(), 0o755);
    files.disconnect().unwrap();
    assert!(!home.connection().exists());
}

#[test]
fn disconnecting_removes_a_linked_connection_and_says_so() {
    let (home, files) = connected();
    let target = home.0.root.join("moved.json");
    fs::rename(home.connection(), &target).unwrap();
    home.0.link(&target, &home.connection());

    let error = files.disconnect().unwrap_err();
    assert_eq!(error, HubError::LinkRemoved);
    assert!(error.to_string().contains("may still hold"), "{error}");
    assert!(!files.is_connected());
    assert!(fs::symlink_metadata(home.connection()).is_err());
    // What the link led to is the owner's to delete.
    assert!(fs::read_to_string(&target).unwrap().contains(TOKEN));
    fs::remove_file(&target).unwrap();
}

#[test]
fn a_linked_connection_is_told_even_if_the_switch_stays() {
    let (home, files) = connected();
    let target = home.0.root.join("moved.json");
    fs::rename(home.connection(), &target).unwrap();
    home.0.link(&target, &home.connection());
    set_mode(&home.0.data(), 0o500);

    assert_eq!(files.disconnect(), Err(HubError::LinkRemoved));
    assert!(files.is_connected());
    // The next try says why it is still on.
    let stuck = Err(HubError::Io(Item::Switch, ErrorKind::PermissionDenied));
    assert_eq!(files.disconnect(), stuck);
    set_mode(&home.0.data(), 0o700);
    fs::remove_file(&target).unwrap();
}

#[test]
fn disconnecting_turns_it_off_without_touching_a_linked_folder() {
    let (home, files) = connected();
    let moved = home.0.root.join("moved");
    fs::rename(home.hub(), &moved).unwrap();
    home.0.link(&moved, &home.hub());

    // A switch that will not go is reported, and it stays on.
    set_mode(&home.0.data(), 0o500);
    let stuck = Err(HubError::Io(Item::Switch, ErrorKind::PermissionDenied));
    assert_eq!(files.disconnect(), stuck);
    assert!(files.is_connected());
    set_mode(&home.0.data(), 0o700);

    let error = files.disconnect().unwrap_err();
    assert_eq!(error, HubError::FolderLeft(Item::Folder, Fault::Link));
    assert!(error.to_string().contains("still on disk"), "{error}");
    assert!(!files.is_connected());
    assert!(moved.join(CONNECTION).exists());
    fs::remove_file(moved.join(CONNECTION)).unwrap();
    // Neither `Home` nor `Scratch` knows the moved folder.
    fs::remove_file(home.hub()).unwrap();
    fs::remove_dir(&moved).unwrap();
}

#[test]
fn disconnecting_turns_it_off_when_the_folder_is_gone() {
    let (home, files) = connected();
    fs::remove_file(home.connection()).unwrap();
    fs::remove_dir(home.hub()).unwrap();
    files.disconnect().unwrap();
    assert!(!home.switch().exists());
}

#[test]
fn a_delete_that_fails_leaves_it_on_to_try_again() {
    let (home, files) = connected();
    set_mode(&home.hub(), 0o500);
    let denied = Err(HubError::Io(Item::Connection, ErrorKind::PermissionDenied));
    assert_eq!(files.disconnect(), denied);
    // Still on, with its token: nothing is left behind "off".
    assert_eq!(files.connection().unwrap().token.as_deref(), Some(TOKEN));
    set_mode(&home.hub(), 0o700);

    // Nor when Rook can't look at the folder.
    set_mode(&home.parent(), 0o000);
    let unseen = Err(HubError::Io(Item::Folder, ErrorKind::PermissionDenied));
    assert_eq!(files.disconnect(), unseen);
    assert!(files.is_connected());
    set_mode(&home.parent(), 0o700);

    files.disconnect().unwrap();
    assert!(!files.is_connected() && !home.connection().exists());
}

#[test]
fn a_leftover_that_cannot_be_deleted_keeps_it_on() {
    let (home, files) = connected();
    let left_over = file::next_to(&home.connection());
    home.0.dir(&left_over);
    let io = Err(HubError::Io(Item::Connection, ErrorKind::IsADirectory));
    assert_eq!(files.disconnect(), io);
    assert!(files.is_connected() && home.connection().exists());
    fs::remove_dir(&left_over).unwrap();
}

#[test]
fn a_switch_that_cannot_be_deleted_is_reported() {
    let (home, files) = connected();
    fs::remove_file(home.switch()).unwrap();
    fs::create_dir(home.switch()).unwrap();
    let io = Err(HubError::Io(Item::Switch, ErrorKind::IsADirectory));
    assert_eq!(files.disconnect(), io);
    fs::remove_dir(home.switch()).unwrap();
}

#[test]
fn a_write_that_fails_is_told_by_its_kind_and_keeps_the_old_file() {
    let (home, files) = connected();
    set_mode(&home.hub(), 0o500);
    let denied = Err(HubError::Io(Item::Connection, ErrorKind::PermissionDenied));
    assert_eq!(files.connect(SERVER, None), denied);
    set_mode(&home.hub(), 0o700);
    assert_eq!(files.connection().unwrap().token.as_deref(), Some(TOKEN));
}

#[test]
fn the_files_are_found_only_from_an_absolute_home() {
    let found = |home: Option<&str>| {
        let var = |name: &str| match name {
            "HOME" => home.map(OsString::from),
            "XDG_DATA_HOME" => Some(OsString::from("/data")),
            _ => None,
        };
        Files::find(var).err()
    };
    assert_eq!(found(None), Some(HubError::NoHome));
    assert_eq!(found(Some("relative")), Some(HubError::NoHome));
    assert_eq!(found(Some("/h")), None);
    assert_eq!(Files::find(|_| None).err(), Some(HubError::NoHome));
}
