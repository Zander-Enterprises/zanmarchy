//! Projects the owner chose with the system's folder chooser, in the fake home:
//! which folders can be one, that a session works in exactly that folder, and
//! that a link put in its place is not followed.

use super::super::folders::{Chosen, FolderPick, check_folder};
use super::*;

impl Room {
    /// Makes a folder in the fake home, outside the projects folder.
    fn work(&self, name: &str) -> PathBuf {
        let path = self.home().join("work").join(name);
        self.scratch.dir(&path);
        path
    }
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

/// The number of a chosen project.
fn number(chosen: Chosen) -> i64 {
    match chosen {
        Chosen::Picked { project, .. } => project,
        Chosen::Project { name } => panic!("{name} is a project by its name"),
    }
}

fn folder_of(room: &Room, id: i64) -> Folder {
    let store = Store::open(&room.db()).unwrap();
    store.session(SessionId(id)).unwrap().unwrap().folder
}

#[test]
fn a_chosen_folder_is_a_project_and_a_session_works_exactly_there() {
    let room = Room::new("chosen");
    let chats = room.chats();
    let site = room.work("site");
    assert_eq!(chats.projects().unwrap().picked, []);

    let chosen = chats.add_project(&site).unwrap();
    let project = number(chosen.clone());
    let path = text(&site);
    assert_eq!(chosen, Chosen::Picked { project, path });
    // Chosen again it is the same project, and it is offered once.
    assert_eq!(chats.add_project(&site).unwrap(), chosen);
    assert_eq!(chats.projects().unwrap().picked, [chosen]);

    let id = chats.create(&FolderPick::Picked { project }, &[]).unwrap();
    assert_eq!(folder_of(&room, id), Folder::Project(site.clone()));
    let view = chats.open(Some(id)).unwrap().folder;
    assert_eq!(
        (view.kind, view.missing, view.problem),
        ("project", false, None)
    );
    // The window starts another session there by this number.
    assert_eq!(view.picked, Some(project));
    assert_eq!(chats.sessions().unwrap()[0].folder.picked, Some(project));
    assert_eq!(chats.project_folder(id).unwrap(), site);
    // A folder in the projects folder and Home have none.
    let named = chats
        .create(&FolderPick::Project { name: "app".into() }, &[])
        .unwrap();
    assert_eq!(chats.open(Some(named)).unwrap().folder.picked, None);
    let home = chats.create(&FolderPick::Home, &[]).unwrap();
    assert_eq!(chats.open(Some(home)).unwrap().folder.picked, None);
    room.stage.plays(complete("yes"));
    let answer = chats.send(id, "go".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert_eq!(room.stage.log().starts.last().unwrap(), &site);
}

#[test]
fn a_folder_in_the_projects_folder_is_named_and_not_kept() {
    let room = Room::new("chosennamed");
    let chats = room.chats();
    let name = "app".to_string();
    let chosen = chats.add_project(&room.scratch.project()).unwrap();
    assert_eq!(chosen, Chosen::Project { name });
    assert_eq!(chats.projects().unwrap().picked, []);
    // One further in is no folder directly in it, so it is kept.
    let inner = room.scratch.project().join("inner");
    room.scratch.dir(&inner);
    number(chats.add_project(&inner).unwrap());
}

#[test]
fn a_chosen_folder_reached_through_a_link_is_kept_by_its_real_path() {
    let room = Room::new("chosenlink");
    let chats = room.chats();
    let site = room.work("site");
    let link = room.home().join("shortcut");
    room.scratch.link(&site, &link);
    let chosen = chats.add_project(&link).unwrap();
    let project = number(chosen.clone());
    let path = text(&site);
    assert_eq!(chosen, Chosen::Picked { project, path });
    let id = chats.create(&FolderPick::Picked { project }, &[]).unwrap();
    assert_eq!(folder_of(&room, id), Folder::Project(site));
}

#[test]
fn what_may_not_be_a_project_is_refused_and_nothing_is_kept() {
    let room = Room::new("chosenrefused");
    let chats = room.chats();
    let hidden = room.home().join(".config/tool");
    room.scratch.dir(&hidden);
    let under_hidden = room.home().join(".cache/build/out");
    room.scratch.dir(&under_hidden);
    let odd = room.work("turned\u{202e}around");
    let file = room.home().join("work/notes.txt");
    room.scratch.file(&file, "");
    // Outside the home folder: the fake home's own folder is above it.
    let above = room.home().parent().unwrap().to_path_buf();
    let beside = above.join("beside");
    room.scratch.dir(&beside);
    for (folder, why) in [
        (room.home(), "is your home folder or holds it"),
        (above, "is your home folder or holds it"),
        (beside, "is not in your home folder"),
        (hidden, "can't be a project"),
        (under_hidden, "can't be a project"),
        (odd, "can't be a project"),
        (file, "is not a folder"),
        (room.home().join("work/nothing"), ""),
        (PathBuf::from("work/site"), "is not an absolute path"),
    ] {
        let refused = chats.add_project(&folder).unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Refused, "{folder:?}");
        assert!(
            refused.message.contains(why),
            "{folder:?}: {}",
            refused.message
        );
    }
    assert_eq!(chats.projects().unwrap().picked, []);
    let store = Store::open(&room.db()).unwrap();
    assert_eq!(store.projects().unwrap(), []);
}

#[test]
fn a_number_that_is_no_project_and_a_folder_that_has_gone_start_no_session() {
    let room = Room::new("chosengone");
    let chats = room.chats();
    let site = room.work("site");
    let project = number(chats.add_project(&site).unwrap());
    for unknown in [project + 1, 0, -1] {
        let pick = FolderPick::Picked { project: unknown };
        assert_eq!(kind(chats.create(&pick, &[])), ErrorKind::FolderMissing);
    }

    fs::remove_dir(&site).unwrap();
    let pick = FolderPick::Picked { project };
    assert_eq!(kind(chats.create(&pick, &[])), ErrorKind::FolderMissing);
    // Not offered while it is gone, and offered again when it is back.
    assert_eq!(chats.projects().unwrap().picked, []);
    fs::create_dir(&site).unwrap();
    assert_eq!(chats.projects().unwrap().picked.len(), 1);
    chats.create(&pick, &[]).unwrap();
}

#[test]
fn a_chosen_folder_replaced_by_a_link_is_not_used_until_it_is_back() {
    let room = Room::new("chosenswapped");
    let chats = room.chats();
    let site = room.work("site");
    let project = number(chats.add_project(&site).unwrap());
    let pick = FolderPick::Picked { project };
    let id = chats.create(&pick, &[]).unwrap();
    room.stage.plays(complete("yes"));
    room.end_of(chats.send(id, "one".into()).unwrap());

    fs::remove_dir(&site).unwrap();
    // To another chosen project as little as to a place nobody chose.
    let other = room.work("other");
    number(chats.add_project(&other).unwrap());
    for target in [other, room.work("private"), room.scratch.project()] {
        room.scratch.link(&target, &site);
        assert_eq!(kind(chats.create(&pick, &[])), ErrorKind::FolderMissing);
        for result in [chats.send(id, "two".into()), chats.retry(id)] {
            assert_eq!(kind(result), ErrorKind::Refused);
        }
        let view = chats.open(Some(id)).unwrap().folder;
        assert!(view.missing);
        assert_eq!(chats.projects().unwrap().picked.len(), 1);
        fs::remove_file(&site).unwrap();
    }
    assert_eq!(room.stage.log().prompts.len(), 1);

    fs::create_dir(&site).unwrap();
    let view = chats.open(Some(id)).unwrap().folder;
    assert_eq!((view.missing, view.problem), (false, None));
}

#[test]
fn a_session_in_a_folder_nobody_chose_is_not_used() {
    let room = Room::new("unchosen");
    let site = room.work("site");
    // As if the store had been written by hand: the folder is real and in the
    // home folder, but it is neither in the projects folder nor chosen.
    let id = room.session_in(site.clone());
    let chats = room.chats();
    assert_eq!(kind(chats.send(id, "go".into())), ErrorKind::Refused);
    assert!(chats.open(Some(id)).unwrap().folder.missing);
    // Choosing it is what makes it usable.
    number(chats.add_project(&site).unwrap());
    assert!(!chats.open(Some(id)).unwrap().folder.missing);
}

/// Each condition decides by itself (MC/DC): in `check_folder` and
/// `check_chosen`, "chosen, not shaped as a worktree, and leads to itself"; in
/// `check_project`, "kept as one of the projects folder and leads to that name
/// there".
#[test]
fn a_project_folder_is_chosen_and_itself_or_kept_in_projects_and_its_name_there() {
    let room = Room::new("checkproject");
    let policy = Policy::new(room.scratch.var(&[])).unwrap();
    let projects = room.home().join("Documents/Projects");
    let app = room.scratch.project();
    let other = projects.join("other");
    room.scratch.dir(&other);
    let site = room.work("site");
    // A folder elsewhere with the name of one in the projects folder.
    let twin = room.work("app");
    let check = |path: &Path, real: &Path, is_chosen: bool| {
        check_folder(&policy, path, real, is_chosen).is_ok()
    };
    // A folder with a worktree's shape is never used as a chosen one: it is
    // no worktree of "app", and a row in the store for it changes nothing.
    let shaped = projects.join(".rook-worktrees/app/task");
    room.scratch.dir(&shaped);
    assert!(!check(&shaped, &shaped, true));
    assert!(!check(&shaped, &shaped, false));

    // The first decision. Chosen and itself: used.
    assert!(check(&site, &site, true));
    // Only "chosen" changes: not used, as it is not kept in the projects folder.
    assert!(!check(&site, &site, false));
    // Only "itself" changes: it leads elsewhere, so not used.
    assert!(!check(&site, &twin, true));

    // The second decision, with the first one false each time. Kept in the
    // projects folder and leading to its name there: used.
    assert!(check(&app, &app, false));
    // Only "leads to its name there" changes: to another project, not used.
    assert!(!check(&app, &other, false));
    // Only "kept in the projects folder" changes: the same real folder, but
    // the path kept is the twin's elsewhere, so not used.
    assert!(!check(&twin, &app, false));
    // Nor if the twin was chosen: a link in its place is another folder.
    assert!(!check(&twin, &app, true));
}

#[test]
fn a_chosen_folder_replaced_by_a_link_to_the_project_of_its_name_is_not_used() {
    let room = Room::new("chosentwin");
    let chats = room.chats();
    // Chosen elsewhere, with the name of a folder in the projects folder.
    let twin = room.work("app");
    let project = number(chats.add_project(&twin).unwrap());
    let id = chats.create(&FolderPick::Picked { project }, &[]).unwrap();
    room.stage.plays(complete("yes"));
    room.end_of(chats.send(id, "one".into()).unwrap());

    fs::remove_dir(&twin).unwrap();
    room.scratch.link(&room.scratch.project(), &twin);
    for result in [chats.send(id, "two".into()), chats.retry(id)] {
        assert_eq!(kind(result), ErrorKind::Refused);
    }
    let view = chats.open(Some(id)).unwrap().folder;
    assert!(view.missing);
    // The reason names the chosen folder, not one in the projects folder.
    let why = format!("and not to {}", text(&twin));
    assert!(view.problem.unwrap().contains(&why));
    assert_eq!(kind(chats.project_folder(id)), ErrorKind::Refused);
    assert_eq!(room.stage.log().prompts.len(), 1);
}

#[test]
fn what_may_be_chosen_is_asked_again_at_every_use() {
    let room = Room::new("chosenagain");
    let hidden = room.home().join(".config/tool");
    room.scratch.dir(&hidden);
    let beside = room.home().parent().unwrap().join("beside");
    room.scratch.dir(&beside);
    // As if the store had been written by hand: Rook never keeps these.
    let mut store = Store::open(&room.db()).unwrap();
    let mut kept = Vec::new();
    for folder in [&hidden, &beside, &room.home()] {
        kept.push(store.add_project(folder).unwrap().0);
    }
    drop(store);
    let sessions: Vec<_> = [&hidden, &beside]
        .map(|folder| room.session_in(folder.clone()))
        .into();

    let chats = room.chats();
    for project in kept {
        let pick = FolderPick::Picked { project };
        assert_eq!(kind(chats.create(&pick, &[])), ErrorKind::Refused);
    }
    for id in sessions {
        assert_eq!(kind(chats.send(id, "go".into())), ErrorKind::Refused);
        assert!(chats.open(Some(id)).unwrap().folder.missing);
    }
    assert_eq!(room.stage.log().prompts.len(), 0);
}

#[test]
fn a_chat_whose_chosen_folder_has_moved_is_relinked_to_the_folder_chosen_now() {
    let room = Room::new("chosenrelink");
    let chats = room.chats();
    let old = room.work("site");
    let pick = FolderPick::Picked {
        project: number(chats.add_project(&old).unwrap()),
    };
    let id = chats.create(&pick, &[]).unwrap();
    let new = room.home().join("work/moved");
    fs::rename(&old, &new).unwrap();
    let project = number(chats.add_project(&new).unwrap());
    let pick = FolderPick::Picked { project };

    chats.relink(id, &text(&old), &pick).unwrap();
    assert_eq!(folder_of(&room, id), Folder::Project(new.clone()));
    let view = chats.open(Some(id)).unwrap().folder;
    assert_eq!((view.missing, view.picked), (false, Some(project)));
    room.stage.plays(complete("yes"));
    let answer = chats.send(id, "go".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert_eq!(room.stage.log().starts, [new]);
}

#[test]
fn a_relink_refuses_what_a_new_session_refuses_with_the_same_words() {
    let room = Room::new("relinkrefused");
    let old = room.work("old");
    let id = room.session_in(old.clone());
    fs::remove_dir(&old).unwrap();
    let chats = room.chats();
    let hidden = room.home().join(".config/tool");
    room.scratch.dir(&hidden);
    // As if the store had been written by hand: Rook never keeps these.
    let mut store = Store::open(&room.db()).unwrap();
    let hidden = store.add_project(&hidden).unwrap().0;
    let home = store.add_project(&room.home()).unwrap().0;
    drop(store);
    let gone = room.work("gone");
    let gone_number = number(chats.add_project(&gone).unwrap());
    let swapped = room.work("swapped");
    let swapped_number = number(chats.add_project(&swapped).unwrap());
    fs::remove_dir(&gone).unwrap();
    fs::remove_dir(&swapped).unwrap();
    room.scratch.link(&room.scratch.project(), &swapped);

    for project in [hidden, home, gone_number, swapped_number, 999] {
        let pick = FolderPick::Picked { project };
        let refused = chats.relink(id, &text(&old), &pick).unwrap_err();
        let new = chats.create(&pick, &[]).unwrap_err();
        assert_eq!(
            (refused.kind, refused.message),
            (new.kind, new.message),
            "{project}"
        );
    }
    assert_eq!(folder_of(&room, id), Folder::Project(old));
}

#[test]
fn a_relink_is_only_to_a_project_named_or_chosen() {
    let room = Room::new("relinkkinds");
    let old = room.work("old");
    let id = room.session_in(old.clone());
    fs::remove_dir(&old).unwrap();
    let chats = room.chats();
    let app = || "app".to_string();
    for pick in [
        FolderPick::Home,
        FolderPick::Worktree {
            project: app(),
            name: "task".into(),
        },
        FolderPick::NewWorktree {
            project: app(),
            task: "task".into(),
        },
    ] {
        let refused = chats.relink(id, &text(&old), &pick).unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Refused, "{pick:?}");
        assert_eq!(
            refused.message,
            "a conversation can be relinked only to a project"
        );
    }
    assert_eq!(folder_of(&room, id), Folder::Project(old));
    // Nothing was made for the refused new worktree.
    let projects = room.home().join("Documents/Projects");
    assert!(!projects.join(".rook-worktrees").exists());
}

#[test]
fn a_folder_in_a_projects_folder_that_is_a_link_out_of_home_is_a_project_by_its_name() {
    let room = Room::new("chosendisk");
    let chats = room.chats();
    let projects = room.home().join("Documents/Projects");
    fs::remove_dir(room.scratch.project()).unwrap();
    fs::remove_dir(&projects).unwrap();
    let disk = room.scratch.root.join("disk");
    room.scratch.dir(&disk.join("app"));
    room.scratch.link(&disk, &projects);
    let name = "app".to_string();
    // By its real path, as the chooser gives it, and through the link.
    for picked in [disk.join("app"), projects.join("app")] {
        let chosen = chats.add_project(&picked).unwrap();
        assert_eq!(chosen, Chosen::Project { name: name.clone() });
    }
    assert_eq!(chats.projects().unwrap().picked, []);
    // Another folder on that disk is outside the home folder, and refused.
    room.scratch.dir(&room.scratch.root.join("other"));
    let refused = chats.add_project(&room.scratch.root.join("other"));
    assert_eq!(kind(refused), ErrorKind::Refused);
}
