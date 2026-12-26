//! Searching the chats, as the window asks for it.

use super::*;
use crate::store::{Role, Store};

fn ask(room: &Room, id: i64, text: &str) {
    let mut store = Store::open(&room.db()).unwrap();
    store
        .add_message(SessionId(id), Role::User, text, None)
        .unwrap();
}

#[test]
fn a_search_names_each_chat_its_folder_and_what_matched() {
    let room = Room::new("searchview");
    let chats = room.chats();
    let id = room.session();
    ask(&room, id, "plant the\nmoonseed");

    let view = chats.search("MOONSEED").unwrap();
    assert!(!view.more);
    let [one] = view.found.as_slice() else {
        panic!("{} chats", view.found.len());
    };
    assert_eq!(one.session, id);
    assert_eq!(one.title.0, "plant the moonseed");
    assert_eq!(one.folder.kind, "project");
    assert_eq!(one.before.0, "plant the ");
    assert_eq!(one.found.0, "moonseed");
    assert_eq!(one.after.0, "");
    // By the folder's name, not by its path; and by the title over two lines.
    assert_eq!(chats.search("app").unwrap().found.len(), 1);
    assert_eq!(chats.search("Documents").unwrap().found, []);
    assert_eq!(chats.search("the moon").unwrap().found.len(), 1);
    assert_eq!(chats.search(" ").unwrap().found, []);
    // Nothing of it prints.
    assert!(!format!("{view:?}").contains("moonseed"));
}

#[test]
fn a_search_lists_fifty_and_its_text_is_bounded() {
    let room = Room::new("searchbounds");
    let chats = room.chats();
    for _ in 0..51 {
        room.session_in(room.home());
    }
    let view = chats.search("home").unwrap();
    assert_eq!((view.found.len(), view.more), (50, true));

    assert!(chats.search(&"é".repeat(200)).is_ok());
    assert_eq!(kind(chats.search(&"é".repeat(201))), ErrorKind::TooLong);
}
