//! What a chat's model is told before the owner's message.

use super::*;
use crate::team::{MAX_WORDS, Role};

const BIBLE: &str = "Never delete a file.";

impl Room {
    fn bible(&self, text: &str) {
        self.scratch
            .file(&self.scratch.project().join("AGENTS.md"), text);
    }

    /// Sends `text`, waits for the answer, and returns what the engine got and
    /// what stands under the answer.
    fn told(&self, chats: &Chats, id: i64, text: &str) -> (usize, String, String) {
        self.stage.plays(complete("yes"));
        let (state, _, problem) = self.end_of(chats.send(id, text.into()).unwrap());
        assert_eq!(state, State::Complete, "{problem}");
        let (start, _, prompt) = self.stage.log().prompts.pop().unwrap();
        (start, prompt, problem)
    }
}

#[test]
fn a_new_conversation_begins_with_the_projects_rules_and_a_follow_up_does_not() {
    let room = Room::new("rules");
    room.bible(BIBLE);
    let chats = room.chats();
    let id = room.session();
    let (_, first, problem) = room.told(&chats, id, "one");
    assert!(first.contains(BIBLE), "{first}");
    assert!(first.ends_with("\n\nThe owner now says:\none"), "{first}");
    assert_eq!(problem, "");
    assert_eq!(room.told(&chats, id, "two").1, "two");

    // Only the owner's words are saved, not what Rook put before them.
    assert_eq!(room.saved(id)[0].content, "one");
    // An engine that has forgotten gets the rules again, before the history.
    room.stage.loses_its_sessions();
    let (_, again, _) = room.told(&chats, id, "three");
    assert!(again.find(BIBLE).unwrap() < again.find("\"two\"").unwrap());
}

#[test]
fn a_home_chat_gets_no_project_rules() {
    let room = Room::new("homerules");
    room.scratch.file(&room.home().join("AGENTS.md"), BIBLE);
    let chats = room.chats();
    let id = chats.open(None).unwrap().session;
    assert_eq!(room.told(&chats, id, "one").1, "one");
}

/// A project kept under a name that may hold secrets: the cloud gets nothing
/// that is in it, its rules neither.
#[test]
fn a_cloud_answer_gets_the_rules_only_by_the_rules_for_a_cloud_read() {
    let room = Room::new("cloudrules");
    let folder = room.scratch.project().with_file_name("secrets");
    room.scratch.file(&folder.join("AGENTS.md"), BIBLE);
    let chats = room.chats();
    let id = room.session_in(folder);
    room.stage.runs_in_the_cloud();
    let (_, prompt, note) = room.told(&chats, id, "one");
    assert_eq!(prompt, "one");
    assert!(note.contains("may hold a password"), "{note}");
}

#[test]
fn a_prompt_that_was_not_sent_says_nothing_of_the_rules() {
    let room = Room::new("unsentrules");
    room.bible(&"x".repeat(prompt::LEAST_HISTORY));
    let chats = room.chats();
    let id = room.session();
    room.stage.breaks("could not start");
    let (state, _, problem) = room.end_of(chats.send(id, "one".into()).unwrap());
    assert_eq!(state, State::Failed);
    assert!(!problem.contains("AGENTS.md"), "{problem}");
}

#[test]
fn the_longest_rules_and_words_leave_room_for_the_history() {
    let room = Room::new("fullroom");
    let chats = room.chats();
    let id = room.session();
    chats
        .set_role_words(Role::Chat, &"w".repeat(MAX_WORDS))
        .unwrap();
    let longest = prompt::LEAST_HISTORY / 4 * 3 - MAX_WORDS;
    room.bible(&"r".repeat(longest));
    room.told(&chats, id, "remember this");
    room.stage.loses_its_sessions();
    let (_, sent, problem) = room.told(&chats, id, "two");
    assert!(sent.contains(&"r".repeat(longest)) && sent.contains("remember this"));
    assert_eq!(problem, "");
    // One byte more is too long.
    room.bible(&"r".repeat(longest + 1));
    room.stage.loses_its_sessions();
    let (_, sent, problem) = room.told(&chats, id, "three");
    assert!(sent.contains("remember this") && problem.contains("too long"));
}

#[test]
fn the_owner_is_told_when_the_model_does_not_get_the_rules() {
    let room = Room::new("longrules");
    room.bible(&"x".repeat(prompt::LEAST_HISTORY));
    let chats = room.chats();
    let id = room.session();
    let (_, sent, problem) = room.told(&chats, id, "one");
    assert!(sent.contains("Read that file before"), "{sent}");
    assert!(problem.contains("too long"), "{problem}");
    // It is saved under the answer, and not said again for a follow-up.
    assert_eq!(room.saved(id)[1].problem.as_deref(), Some(problem.as_str()));
    assert_eq!(room.told(&chats, id, "two").2, "");
}

/// The engine may get less room than the chat allowed for.
#[test]
fn rules_too_long_for_the_engine_do_not_stop_the_chat() {
    let room = Room::new("tightrules");
    room.bible(&"r".repeat(5000));
    let chats = room.chats();
    let id = room.session();
    room.stage.takes_first_prompts_of(4096);
    let (_, sent, problem) = room.told(&chats, id, "one");
    assert!(sent.len() <= 4096 && sent.ends_with("\none"), "{sent}");
    assert!(sent.contains("Read that file before"), "{sent}");
    assert!(problem.contains("too long"), "{problem}");
}

#[test]
fn rules_and_history_share_the_room() {
    let room = Room::new("sharedroom");
    room.bible(&"r".repeat(prompt::LEAST_HISTORY / 2));
    let chats = room.chats();
    let id = room.session();
    for _ in 0..12 {
        room.told(&chats, id, &"h".repeat(MAX_MESSAGE));
    }
    room.stage.loses_its_sessions();
    let (_, sent, _) = room.told(&chats, id, "last");
    let repeated = sent.matches('h').count();
    assert!(repeated > MAX_MESSAGE && repeated < prompt::LEAST_HISTORY / 2 + 100);
}

#[test]
fn new_words_for_the_chat_reach_it_with_the_next_message() {
    let room = Room::new("words");
    let chats = room.chats();
    let id = room.session();
    assert_eq!(
        room.told(&chats, id, "one"),
        (1, "one".into(), String::new())
    );
    chats
        .set_role_words(Role::Chat, " Answer in Dutch. ")
        .unwrap();
    let (start, sent, _) = room.told(&chats, id, "two");
    assert_eq!(start, 2, "the old conversation began without them");
    assert!(sent.contains("\nAnswer in Dutch.\n") && sent.contains("\"one\""));
    assert_eq!(
        room.told(&chats, id, "three"),
        (2, "three".into(), String::new())
    );
    // Another role's words are none of the chat's business.
    chats.set_role_words(Role::Coder, "Write tests.").unwrap();
    assert_eq!(room.told(&chats, id, "four").1, "four");
}

#[test]
fn words_are_kept_for_each_role_until_they_are_taken_back() {
    let room = Room::new("rolewords");
    let chats = room.chats();
    let words = |chats: &Chats, role| {
        let roles = chats.roles().unwrap();
        roles
            .into_iter()
            .find(|view| view.role == role)
            .unwrap()
            .words
    };
    for role in Role::ALL {
        assert_eq!(words(&chats, role), None);
        chats.set_role_words(role, &format!("as {role:?}")).unwrap();
    }
    drop(chats);
    let chats = room.chats();
    for role in Role::ALL {
        assert_eq!(words(&chats, role), Some(format!("as {role:?}")));
        // Blank words, and Rook's own, are no words of the owner's.
        chats.set_role_words(role, " \n").unwrap();
        assert_eq!(words(&chats, role), None);
        chats.set_role_words(role, role.default_words()).unwrap();
        assert_eq!(words(&chats, role), None);
    }
}

#[test]
fn words_that_are_too_long_are_refused_and_the_old_ones_stay() {
    let room = Room::new("longwords");
    let chats = room.chats();
    let longest = "x".repeat(MAX_WORDS);
    chats.set_role_words(Role::Coder, &longest).unwrap();
    let more = chats.set_role_words(Role::Coder, &format!("{longest}x"));
    assert_eq!(kind(more), ErrorKind::TooLong);
    let roles = chats.roles().unwrap();
    let coder = roles.iter().find(|view| view.role == Role::Coder).unwrap();
    assert_eq!(coder.words.as_ref(), Some(&longest));
}
