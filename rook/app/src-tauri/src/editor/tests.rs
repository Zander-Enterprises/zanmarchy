//! The editor without a window, with fake homes and projects under a temporary
//! folder. Nothing here reads the real HOME or a real secret.

use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::list_folder;
use super::names::Limits;
use super::{Desk, Editor, EntryKind, Listing, MAX_BYTES, MAX_ENTRIES, OpenAnswer};
use crate::git::run::{Args, Git};
use crate::policy::Policy;
use crate::policy::testing::Scratch;
use crate::store::{Folder, Store, file};

pub(super) struct Room {
    pub(super) scratch: Scratch,
    db: PathBuf,
}

impl Room {
    pub(super) fn new(name: &str) -> Room {
        let scratch = Scratch::new(&format!("editor-{name}"));
        let data = scratch.data();
        scratch.dir(&data);
        fs::set_permissions(&data, fs::Permissions::from_mode(0o700)).unwrap();
        let db = data.join(file::FILE_NAME);
        scratch.file(&db, "");
        Room { scratch, db }
    }

    pub(super) fn desk(&self) -> Desk {
        let db = self.db.clone();
        Desk {
            open_store: Box::new(move || Store::open(&db)),
            var: Box::new(self.scratch.var(&[])),
        }
    }

    pub(super) fn editor(&self) -> Editor {
        Editor::new(self.desk())
    }

    pub(super) fn project(&self) -> PathBuf {
        self.scratch.project()
    }

    fn home(&self) -> PathBuf {
        self.scratch.home()
    }

    pub(super) fn file(&self, path: &Path, text: &str) {
        self.scratch.file(path, text);
    }

    fn bytes(&self, path: &Path, bytes: &[u8]) {
        self.scratch.dir(path.parent().unwrap());
        fs::write(path, bytes).unwrap();
        self.scratch.adopt(path);
    }

    fn link(&self, target: &Path, path: &Path) {
        self.scratch.link(target, path);
    }

    fn fifo(&self, path: &Path) {
        self.scratch.dir(path.parent().unwrap());
        let name = CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: name is a valid C string and the path is under our scratch folder.
        let made = unsafe { libc::mkfifo(name.as_ptr(), 0o600) };
        assert_eq!(
            made,
            0,
            "mkfifo failed: {}",
            std::io::Error::last_os_error()
        );
        self.scratch.adopt(path);
    }

    fn session_in(&self, folder: Folder) -> i64 {
        let mut store = Store::open(&self.db).unwrap();
        store.create_session(&folder, "").unwrap().0
    }

    pub(super) fn project_session(&self) -> i64 {
        self.session_in(Folder::Project(self.project()))
    }
}

fn refused<T: std::fmt::Debug>(result: Result<T, String>) -> String {
    match result {
        Ok(value) => panic!("it should be refused, but got {value:?}"),
        Err(why) => why,
    }
}

fn text(answer: OpenAnswer) -> (String, String) {
    match answer {
        OpenAnswer::Text { text, stamp } => (text, stamp),
        OpenAnswer::Ask { .. } => panic!("it should have opened, not asked"),
    }
}

#[test]
fn a_plain_file_opens_with_its_exact_text_including_windows_line_endings() {
    let room = Room::new("plain");
    let session = room.project_session();
    let path = room.project().join("notes.txt");
    let exact = "first\r\nsecond\r\n\r\nlast";
    room.file(&path, exact);

    let (got, stamp) = text(room.editor().open(session, "notes.txt", None).unwrap());
    assert_eq!(got, exact);
    assert!(!stamp.is_empty());
}

#[test]
fn the_stamp_names_the_version_read_and_changes_with_the_text() {
    let room = Room::new("stamp");
    let session = room.project_session();
    let path = room.project().join("file.txt");
    room.file(&path, "first");
    let editor = room.editor();

    let (_, one) = text(editor.open(session, "file.txt", None).unwrap());
    let (_, again) = text(editor.open(session, "file.txt", None).unwrap());
    assert_eq!(one, again);

    let parts: Vec<_> = one.split(':').collect();
    assert_eq!(parts.len(), 5);
    let meta = fs::metadata(&path).unwrap();
    assert_eq!(parts[0], meta.dev().to_string());
    assert_eq!(parts[1], meta.ino().to_string());
    assert_eq!(parts[2], meta.len().to_string());
    let change_ns = i128::from(meta.ctime()) * 1_000_000_000 + i128::from(meta.ctime_nsec());
    assert_eq!(parts[3], change_ns.to_string());
    let hash: [u8; 32] = Sha256::digest(b"first").into();
    let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(parts[4], hex);

    fs::write(&path, "other").unwrap();
    let (changed, two) = text(editor.open(session, "file.txt", None).unwrap());
    assert_eq!(changed, "other");
    assert_ne!(one, two);
}

#[test]
fn a_file_at_the_limit_opens_and_one_byte_more_is_refused() {
    let room = Room::new("limit");
    let session = room.project_session();
    let at_limit = room.project().join("at-limit.txt");
    let over = room.project().join("over.txt");
    let exact = vec![b'a'; MAX_BYTES as usize];
    room.bytes(&at_limit, &exact);
    let mut bigger = exact;
    bigger.push(b'a');
    room.bytes(&over, &bigger);

    let editor = room.editor();
    let (got, _) = text(editor.open(session, "at-limit.txt", None).unwrap());
    assert_eq!(got.len() as u64, MAX_BYTES);

    let why = refused(editor.open(session, "over.txt", None));
    assert!(why.contains("larger"), "{why}");
}

#[test]
fn a_path_that_goes_up_with_two_dots_is_refused() {
    let room = Room::new("dots");
    let session = room.project_session();
    room.file(&room.project().join("in.txt"), "inside");
    room.file(&room.project().join("sub/file.txt"), "nested");
    let editor = room.editor();

    let (got, _) = text(editor.open(session, "sub/file.txt", None).unwrap());
    assert_eq!(got, "nested");
    let why = refused(editor.open(session, "sub/../in.txt", None));
    assert!(why.contains(".."), "{why}");
    let why = refused(editor.list(session, "sub/.."));
    assert!(why.contains(".."), "{why}");
    let listing = editor.list(session, "sub").unwrap();
    assert_eq!(listing.entries.len(), 1);
}

fn asked(answer: Result<OpenAnswer, String>) -> String {
    match answer.unwrap() {
        OpenAnswer::Ask { file } => file,
        OpenAnswer::Text { .. } => panic!("it should have asked first"),
    }
}

#[test]
fn a_file_that_may_hold_a_sign_in_under_another_name_asks_too() {
    let room = Room::new("ask-names");
    let session = room.project_session();
    let project = room.project();
    room.file(&project.join(".env"), "TOKEN=not-real\n");
    room.link(&project.join(".env"), &project.join("link.txt"));
    room.file(&project.join("one.txt"), "two names");
    let (one, two) = (project.join("one.txt"), project.join("two.txt"));
    room.scratch.hard_link(&one, &two);
    let editor = room.editor();

    asked(editor.open(session, "link.txt", None));
    asked(editor.open(session, "one.txt", None));
}

#[test]
fn a_yes_is_only_for_the_file_that_was_asked_about() {
    let room = Room::new("ask-swap");
    let session = room.project_session();
    let project = room.project();
    room.file(&project.join(".env"), "TOKEN=one\n");
    room.file(&project.join(".env.local"), "TOKEN=two\n");
    let link = project.join("settings");
    room.link(&project.join(".env"), &link);
    let editor = room.editor();
    let first = asked(editor.open(session, "settings", None));

    fs::remove_file(&link).unwrap();
    room.link(&project.join(".env.local"), &link);
    let second = asked(editor.open(session, "settings", Some(&first)));
    assert_ne!(first, second);
    let (got, _) = text(editor.open(session, "settings", Some(&second)).unwrap());
    assert_eq!(got, "TOKEN=two\n");
}

// The chat refuses such a folder by the same rule.
#[test]
fn a_project_folder_replaced_by_a_link_is_refused() {
    let room = Room::new("replaced");
    let elsewhere = room.home().join("Documents/letters");
    room.file(&elsewhere.join("letter.txt"), "private");
    let replaced = room.home().join("Documents/Projects/replaced");
    let session = room.session_in(Folder::Project(replaced.clone()));
    room.link(&elsewhere, &replaced);
    let editor = room.editor();

    let why = refused(editor.list(session, ""));
    assert!(why.contains("so it is not used"), "{why}");
    let why = refused(editor.open(session, "letter.txt", None));
    assert!(why.contains("so it is not used"), "{why}");
}

#[test]
fn a_private_folder_is_not_listed() {
    let room = Room::new("private-folder");
    let session = room.project_session();
    room.file(&room.project().join(".ssh/id_rsa"), "not a real key");
    let why = refused(room.editor().list(session, ".ssh"));
    assert!(!why.contains("id_rsa"), "{why}");
}

#[test]
fn nothing_is_told_about_what_a_link_leads_to_outside() {
    let room = Room::new("outside-kind");
    let session = room.project_session();
    let project = room.project();
    let outside = room.scratch.root.join("outside");
    room.scratch.dir(&outside);
    room.link(&outside, &project.join("there"));
    room.link(&room.scratch.root.join("gone"), &project.join("nowhere"));
    let editor = room.editor();

    let listing = editor.list(session, "").unwrap();
    for name in ["there", "nowhere"] {
        let entry = listing.entries.iter().find(|entry| entry.name == name);
        let entry = entry.unwrap();
        assert_eq!(
            (entry.kind, entry.refused),
            (EntryKind::File, true),
            "{name}"
        );
    }
    let there = refused(editor.open(session, "there", None));
    let nowhere = refused(editor.open(session, "nowhere", None));
    assert_eq!(there.replace("there", ""), nowhere.replace("nowhere", ""));
    let listed = |name: &str| editor.list(session, name).unwrap_err().replace(name, "");
    assert_eq!(listed("there"), listed("nowhere"));
}

#[test]
fn an_absolute_path_is_refused() {
    let room = Room::new("absolute");
    let session = room.project_session();
    let path = room.project().join("in.txt");
    room.file(&path, "inside");
    let editor = room.editor();

    let (got, _) = text(editor.open(session, "in.txt", None).unwrap());
    assert_eq!(got, "inside");
    let why = refused(editor.open(session, path.to_str().unwrap(), None));
    assert!(why.contains("absolute"), "{why}");
    let why = refused(editor.list(session, room.project().to_str().unwrap()));
    assert!(why.contains("absolute"), "{why}");
}

#[test]
fn a_link_that_leads_outside_the_project_is_refused() {
    let room = Room::new("link-out");
    let session = room.project_session();
    let project = room.project();
    let outside = room.scratch.root.join("outside.txt");
    room.file(&outside, "outside");
    room.link(&outside, &project.join("out.txt"));
    room.file(&project.join("real.txt"), "linked");
    room.link(&project.join("real.txt"), &project.join("in-link.txt"));
    room.file(&project.join("inside.txt"), "inside");
    let editor = room.editor();

    let (got, _) = text(editor.open(session, "inside.txt", None).unwrap());
    assert_eq!(got, "inside");
    let (got, _) = text(editor.open(session, "in-link.txt", None).unwrap());
    assert_eq!(got, "linked");
    let why = refused(editor.open(session, "out.txt", None));
    assert!(why.contains("outside"), "{why}");

    let listing = editor.list(session, "").unwrap();
    let out = listing
        .entries
        .iter()
        .find(|entry| entry.name == "out.txt")
        .unwrap();
    assert!(out.refused);
    assert_eq!(out.kind, EntryKind::File);
    let in_link = listing
        .entries
        .iter()
        .find(|entry| entry.name == "in-link.txt")
        .unwrap();
    assert!(!in_link.refused);
}

#[test]
fn a_deny_listed_file_is_refused_by_its_name_and_by_a_link_to_it() {
    let room = Room::new("denied");
    let session = room.project_session();
    let project = room.project();
    let secret = project.join(".netrc");
    room.file(&secret, "machine example.invalid\n");
    room.link(&secret, &project.join("looks-innocent.txt"));
    room.file(&project.join("ok.txt"), "ok");
    let editor = room.editor();

    let (got, _) = text(editor.open(session, "ok.txt", None).unwrap());
    assert_eq!(got, "ok");
    let why = refused(editor.open(session, ".netrc", None));
    assert!(why.contains("private"), "{why}");
    let why = refused(editor.open(session, "looks-innocent.txt", None));
    assert!(why.contains("private"), "{why}");

    let listing = editor.list(session, "").unwrap();
    let link = listing
        .entries
        .iter()
        .find(|entry| entry.name == "looks-innocent.txt")
        .unwrap();
    assert!(link.refused);
}

#[test]
fn a_sign_in_file_asks_first_and_opens_when_confirmed() {
    let room = Room::new("ask");
    let session = room.project_session();
    let path = room.project().join(".env");
    room.file(&path, "TOKEN=not-real\n");
    let editor = room.editor();

    let file = asked(editor.open(session, ".env", None));
    let (got, _) = text(editor.open(session, ".env", Some(&file)).unwrap());
    assert_eq!(got, "TOKEN=not-real\n");

    let listing = editor.list(session, "").unwrap();
    let env = listing
        .entries
        .iter()
        .find(|entry| entry.name == ".env")
        .unwrap();
    assert!(!env.refused);
}

#[test]
fn a_session_uses_only_its_own_project_folder() {
    let room = Room::new("other-session");
    let other = room.home().join("Documents/Projects/other");
    room.scratch.dir(&other);
    let first = room.project_session();
    let second = room.session_in(Folder::Project(other.clone()));
    room.file(&room.project().join("same.txt"), "from app");
    room.file(&other.join("same.txt"), "from other");
    room.file(&room.project().join("only-app.txt"), "only app");
    room.file(&other.join("only-other.txt"), "only other");
    let editor = room.editor();

    let (a, _) = text(editor.open(first, "same.txt", None).unwrap());
    let (b, _) = text(editor.open(second, "same.txt", None).unwrap());
    assert_eq!(a, "from app");
    assert_eq!(b, "from other");

    assert!(editor.open(second, "only-app.txt", None).is_err());
    assert!(editor.open(first, "only-other.txt", None).is_err());
    let listing = editor.list(second, "").unwrap();
    let names: Vec<_> = listing
        .entries
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(names, ["only-other.txt", "same.txt"]);
    let listing = editor.list(first, "").unwrap();
    let names: Vec<_> = listing
        .entries
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(names, ["only-app.txt", "same.txt"]);

    room.link(
        &other.join("same.txt"),
        &room.project().join("other-same.txt"),
    );
    room.link(&other, &room.project().join("other-folder"));
    let why = refused(editor.open(first, "other-same.txt", None));
    assert!(why.contains("outside"), "{why}");
    let why = refused(editor.open(first, "other-folder/same.txt", None));
    assert!(why.contains("outside"), "{why}");
    let why = refused(editor.list(first, "other-folder"));
    assert!(why.contains("outside"), "{why}");
}

#[test]
fn home_sessions_and_projects_that_hold_home_are_refused() {
    let room = Room::new("home");
    room.file(&room.home().join("note.txt"), "home");
    room.file(&room.project().join("in.txt"), "inside");
    let project = room.project_session();
    let home_session = room.session_in(Folder::Home(room.home()));
    let home_project = room.session_in(Folder::Project(room.home()));
    let root_project = room.session_in(Folder::Project(room.scratch.root.clone()));
    let editor = room.editor();

    let (got, _) = text(editor.open(project, "in.txt", None).unwrap());
    assert_eq!(got, "inside");
    for session in [home_session, home_project, root_project] {
        let why = refused(editor.open(session, "note.txt", None));
        assert!(
            why.contains("project folders only") || why.contains("holds it"),
            "{why}"
        );
        assert!(editor.list(session, "").is_err());
    }
}

#[test]
fn a_device_or_pipe_is_refused() {
    let room = Room::new("special");
    let session = room.project_session();
    room.file(&room.project().join("ok.txt"), "ok");
    room.fifo(&room.project().join("pipe"));
    room.link(Path::new("/dev/null"), &room.project().join("null"));
    let editor = room.editor();

    let (got, _) = text(editor.open(session, "ok.txt", None).unwrap());
    assert_eq!(got, "ok");
    let why = refused(editor.open(session, "pipe", None));
    assert!(why.contains("not a file or a folder"), "{why}");
    // A device lies outside every project, so it is refused before it is looked at.
    let why = refused(editor.open(session, "null", None));
    assert!(why.contains("outside"), "{why}");
    let listing = editor.list(session, "").unwrap();
    for name in ["pipe", "null"] {
        let entry = listing
            .entries
            .iter()
            .find(|entry| entry.name == name)
            .unwrap();
        assert!(entry.refused, "{name}");
    }
}

#[test]
fn a_nul_byte_or_non_utf8_bytes_are_refused() {
    let room = Room::new("bytes");
    let session = room.project_session();
    room.file(&room.project().join("plain.txt"), "plain");
    room.bytes(&room.project().join("nul.txt"), b"before\0after");
    room.bytes(
        &room.project().join("binary.txt"),
        &[0xff, 0xfe, 0x01, 0x02],
    );
    let editor = room.editor();

    let (got, _) = text(editor.open(session, "plain.txt", None).unwrap());
    assert_eq!(got, "plain");
    let why = refused(editor.open(session, "nul.txt", None));
    assert!(why.contains("NUL"), "{why}");
    let why = refused(editor.open(session, "binary.txt", None));
    assert!(why.contains("UTF-8"), "{why}");
}

#[test]
fn listing_is_sorted_folders_first_and_leaves_out_dot_git() {
    let room = Room::new("listing");
    let session = room.project_session();
    let project = room.project();
    room.file(&project.join("z.txt"), "z");
    room.file(&project.join("a.txt"), "a");
    room.scratch.dir(&project.join("beta"));
    room.scratch.dir(&project.join("alpha"));
    room.file(&project.join(".git/config"), "[core]\n");
    room.file(&project.join("src/main.rs"), "fn main() {}\n");
    let editor = room.editor();

    let listing = editor.list(session, "").unwrap();
    assert!(!listing.cut);
    let shown: Vec<_> = listing
        .entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry.kind, entry.refused))
        .collect();
    assert_eq!(
        shown,
        [
            ("alpha", EntryKind::Folder, false),
            ("beta", EntryKind::Folder, false),
            ("src", EntryKind::Folder, false),
            ("a.txt", EntryKind::File, false),
            ("z.txt", EntryKind::File, false),
        ]
    );
    let a = listing
        .entries
        .iter()
        .find(|entry| entry.name == "a.txt")
        .unwrap();
    assert_eq!(a.path, "a.txt");

    let nested = editor.list(session, "src").unwrap();
    let nested: Vec<_> = nested
        .entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry.path.as_str()))
        .collect();
    assert_eq!(nested, [("main.rs", "src/main.rs")]);
}

#[test]
fn listing_marks_policy_refused_entries_which_cannot_be_opened() {
    let room = Room::new("listing-refused");
    let session = room.project_session();
    let project = room.project();
    room.file(&project.join(".netrc"), "machine example.invalid\n");
    room.file(&project.join(".ssh/id_rsa"), "not a real key");
    room.file(&project.join("ok.txt"), "ok");
    room.file(&project.join("space "), "spaced");
    let editor = room.editor();

    let listing: Listing = editor.list(session, "").unwrap();
    let find = |name: &str| {
        listing
            .entries
            .iter()
            .find(|entry| entry.name == name)
            .unwrap()
    };
    assert!(find(".ssh").refused);
    assert_eq!(find(".ssh").kind, EntryKind::Folder);
    assert!(find(".netrc").refused);
    assert_eq!(find(".netrc").kind, EntryKind::File);
    assert!(find("space ").refused);
    assert!(!find("ok.txt").refused);

    assert!(editor.open(session, ".netrc", None).is_err());
    assert!(editor.open(session, ".ssh/id_rsa", None).is_err());
    assert!(editor.open(session, "space ", None).is_err());
    assert!(matches!(
        editor.open(session, "ok.txt", None).unwrap(),
        OpenAnswer::Text { .. }
    ));
}

// The swap falls between judging the folder and listing it.
#[test]
fn a_folder_swapped_for_a_link_after_it_was_judged_lists_nothing_from_outside() {
    let room = Room::new("swapped");
    let project = room.project();
    let outside = room.scratch.root.join("outside");
    room.file(&outside.join("private-name.txt"), "outside");
    room.file(&project.join("sub/mine.txt"), "inside");
    let policy = Policy::new(room.scratch.var(&[])).unwrap();
    let project = room
        .editor()
        .project_folder(&policy, &Folder::Project(project))
        .unwrap();
    let judged = policy.editor_folder(&project, Path::new("sub")).unwrap();

    fs::rename(project.join("sub"), project.join("moved")).unwrap();
    room.link(&outside, &project.join("sub"));

    let listing = list_folder(&judged, "sub").unwrap();
    let names: Vec<_> = listing.entries.iter().map(|entry| &entry.name).collect();
    assert_eq!(names, ["mine.txt"]);
    assert!(listing.entries[0].refused);
}

#[test]
fn a_listing_stops_at_five_thousand_entries_and_says_it_was_cut() {
    let room = Room::new("cut");
    let session = room.project_session();
    let many = room.project().join("many");
    room.scratch.dir(&many);
    for number in 0..MAX_ENTRIES {
        room.file(&many.join(format!("file-{number:04}.txt")), "");
    }
    let editor = room.editor();

    let listing = editor.list(session, "many").unwrap();
    assert_eq!(listing.entries.len(), MAX_ENTRIES);
    assert!(!listing.cut);

    room.file(&many.join("one-more.txt"), "");
    let listing = editor.list(session, "many").unwrap();
    assert_eq!(listing.entries.len(), MAX_ENTRIES);
    assert!(listing.cut);
}

fn git_init(folder: &Path) {
    let git = Git::find().unwrap();
    git.change(folder, &Args::new("init").opt("--quiet"))
        .unwrap();
}

#[test]
fn the_names_are_of_the_files_that_the_tree_would_open() {
    let room = Room::new("names");
    let session = room.project_session();
    let project = room.project();
    let outside = room.scratch.root.join("outside");
    room.file(&outside.join("private-name.txt"), "outside");
    for name in [
        "b.txt",
        ".env",
        "sub/deep/c.txt",
        ".netrc",
        ".ssh/id_rsa",
        "space ",
        ".git/inside",
    ] {
        room.file(&project.join(name), "x");
    }
    room.link(&project.join("b.txt"), &project.join("a-link"));
    room.link(&project.join("sub"), &project.join("folder-link"));
    room.link(&outside, &project.join("out-folder"));
    room.link(&outside.join("private-name.txt"), &project.join("out-file"));
    room.fifo(&project.join("pipe"));

    let names = room.editor().files(session).unwrap();
    assert_eq!(names.files, [".env", "a-link", "b.txt", "sub/deep/c.txt"]);
    assert!(!names.cut);
}

// The root's deny list knows no credential file; the nested repository's does.
#[test]
fn the_names_follow_the_deny_list_of_a_nested_repository() {
    let room = Room::new("names-nested");
    let session = room.project_session();
    let project = room.project();
    let kept = project.join("vendor/kept-by-git");
    let config = format!("[credential]\n\thelper = store --file={}\n", kept.display());
    room.scratch.repository(&project.join("vendor"), &config);
    room.file(&kept, "not a real password");
    room.file(&project.join("vendor/ok.txt"), "ok");

    let editor = room.editor();
    let listed = editor.list(session, "vendor").unwrap();
    assert!(
        listed
            .entries
            .iter()
            .any(|entry| entry.name == "kept-by-git" && entry.refused)
    );
    assert_eq!(editor.files(session).unwrap().files, ["vendor/ok.txt"]);
}

#[test]
fn without_git_built_and_downloaded_folders_are_left_out() {
    let room = Room::new("names-built");
    let session = room.project_session();
    let project = room.project();
    for name in [
        "target/debug/app",
        "node_modules/a/index.js",
        "src/target",
        "src/main.rs",
    ] {
        room.file(&project.join(name), "x");
    }
    let names = room.editor().files(session).unwrap();
    assert_eq!(names.files, ["src/main.rs", "src/target"]);
}

#[test]
fn what_git_ignores_is_left_out_and_nothing_else() {
    let room = Room::new("names-ignored");
    let session = room.project_session();
    let project = room.project();
    room.file(&project.join(".gitignore"), "built/\n*.log\n");
    for name in [
        "built/out",
        "a.log",
        "src/b.log",
        "src/main.rs",
        "target/kept",
    ] {
        room.file(&project.join(name), "x");
    }
    git_init(&project);

    let names = room.editor().files(session).unwrap();
    assert_eq!(names.files, [".gitignore", "src/main.rs", "target/kept"]);
}

#[test]
fn a_project_that_an_outer_repository_ignores_keeps_the_rule_without_git() {
    let room = Room::new("names-outer");
    let session = room.project_session();
    let project = room.project();
    let outer = project.parent().unwrap();
    let folder = project.file_name().unwrap().to_str().unwrap();
    room.file(&outer.join(".gitignore"), &format!("{folder}/\n"));
    room.file(&project.join("node_modules/a.js"), "x");
    room.file(&project.join("main.rs"), "x");
    git_init(outer);

    assert_eq!(room.editor().files(session).unwrap().files, ["main.rs"]);
}

#[test]
fn the_names_are_cut_at_each_limit_and_say_so() {
    let room = Room::new("names-limits");
    let session = room.project_session();
    let project = room.project();
    for name in ["a", "b", "one/c", "one/two/d"] {
        room.file(&project.join(name), "x");
    }
    let editor = room.editor();
    let limits = |files, depth, seconds| Limits {
        files,
        depth,
        time: Duration::from_secs(seconds),
    };
    let within = |limits| editor.files_within(session, limits).unwrap();

    let all = within(limits(4, 2, 60));
    assert_eq!(all.files, ["a", "b", "one/c", "one/two/d"]);
    assert!(!all.cut);

    let few = within(limits(3, 2, 60));
    assert_eq!(few.files, ["a", "b", "one/c"]);
    assert!(few.cut);

    let shallow = within(limits(4, 1, 60));
    assert_eq!(shallow.files, ["a", "b", "one/c"]);
    assert!(shallow.cut);

    let late = within(limits(4, 2, 0));
    assert!(late.files.is_empty());
    assert!(late.cut);
}

#[test]
fn a_home_session_gets_no_names() {
    let room = Room::new("names-home");
    let session = room.session_in(Folder::Home(room.home()));
    let why = refused(room.editor().files(session));
    assert!(why.contains("project folders only"), "{why}");
}
