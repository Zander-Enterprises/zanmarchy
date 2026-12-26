//! Naming a chat, as the window asks for it.

use super::*;
use crate::store::{Role, Store};

#[test]
fn a_chat_takes_a_name_and_gives_it_up_again() {
    let room = Room::new("rename");
    let chats = room.chats();
    let id = room.session();
    let mut store = Store::open(&room.db()).unwrap();
    store
        .add_message(SessionId(id), Role::User, "first question", None)
        .unwrap();
    drop(store);
    let title = |chats: &Chats| chats.sessions().unwrap()[0].title.0.clone();

    chats.rename(id, "  My\n forest ").unwrap();
    assert_eq!(title(&chats), "My forest");
    // It survives a restart.
    drop(chats);
    let chats = room.chats();
    assert_eq!(title(&chats), "My forest");
    assert_eq!(chats.search("my forest").unwrap().found.len(), 1);

    assert_eq!(kind(chats.rename(id, &"é".repeat(81))), ErrorKind::TooLong);
    assert_eq!(title(&chats), "My forest");
    chats.rename(id, &"é".repeat(80)).unwrap();
    assert_eq!(title(&chats), "é".repeat(80));

    chats.rename(id, " \t ").unwrap();
    assert_eq!(title(&chats), "first question");
    assert_eq!(kind(chats.rename(id + 1, "x")), ErrorKind::NoSession);
    chats.close();
    assert_eq!(kind(chats.rename(id, "x")), ErrorKind::Closing);
}
