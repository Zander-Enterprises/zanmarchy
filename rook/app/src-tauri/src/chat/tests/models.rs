//! The model choice for all chats and the pin to one chat (#60).

use super::engine::Does;
use super::*;
use crate::runtime::machines::ChosenMachine;

/// A complete answer that says which model gave it.
fn complete(text: &'static str) -> [Does; 2] {
    [Does::Say(text), Does::Done(Some("m"))]
}

#[test]
fn rooks_start_is_told_the_choice_for_every_chat_and_no_pin() {
    let room = Room::new("choice-at-start");
    let chats = room.chats();
    assert_eq!(chats.chosen_model(), None);
    let chat = room.session();
    chats.pin_model(chat, Some("pinned-model")).unwrap();
    assert_eq!(chats.chosen_model(), None);
    chats.choose_model(chat, "chosen-model").unwrap();
    drop(chats);
    assert_eq!(room.chats().chosen_model().as_deref(), Some("chosen-model"));
}

#[test]
fn a_store_that_cant_be_read_counts_as_no_choice_at_start() {
    let room = Room::new("choice-unreadable");
    std::fs::write(room.db(), "not a database, and longer than its header").unwrap();
    assert_eq!(room.chats().chosen_model(), None);
}

#[test]
fn the_choice_for_every_chat_is_saved_and_used_after_a_restart() {
    let room = Room::new("choice");
    let chats = room.chats();
    let (a, b) = (room.session(), room.session());
    chats.choose_model(a, "chosen-model").unwrap();
    assert_eq!(
        Store::open(&room.db())
            .unwrap()
            .chosen_model()
            .unwrap()
            .as_deref(),
        Some("chosen-model")
    );
    // Another chat sees the same choice.
    assert_eq!(
        chats.open(Some(b)).unwrap().chosen_model.as_deref(),
        Some("chosen-model")
    );
    drop(chats);

    // After a restart a message uses it.
    let chats = room.chats();
    room.stage.plays(complete("ok"));
    let answer = chats.send(b, "hi".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert_eq!(
        room.stage.log().asked_models.last(),
        Some(&Some("chosen-model".to_string()))
    );

    // A pin wins for its chat only, and unpinning returns to the choice.
    chats.pin_model(a, Some("pinned-model")).unwrap();
    room.stage.plays(complete("ok"));
    let answer = chats.send(a, "hi".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert_eq!(
        room.stage.log().asked_models.last(),
        Some(&Some("pinned-model".to_string()))
    );
    room.stage.plays(complete("ok"));
    let answer = chats.send(b, "hi".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert_eq!(
        room.stage.log().asked_models.last(),
        Some(&Some("chosen-model".to_string()))
    );

    assert_eq!(
        chats.open(Some(a)).unwrap().pinned_model.as_deref(),
        Some("pinned-model")
    );
    chats.pin_model(a, None).unwrap();
    assert_eq!(chats.open(Some(a)).unwrap().pinned_model, None);
    room.stage.plays(complete("ok"));
    let answer = chats.send(a, "hi".into()).unwrap();
    assert_eq!(room.end_of(answer).0, State::Complete);
    assert_eq!(
        room.stage.log().asked_models.last(),
        Some(&Some("chosen-model".to_string()))
    );
}

#[test]
fn the_view_names_the_pinned_and_chosen_model() {
    let room = Room::new("modelview");
    let chats = room.chats();
    let id = room.session();
    let view = chats.open(Some(id)).unwrap();
    assert_eq!(view.pinned_model, None);
    assert_eq!(view.chosen_model, None);
    // Opening a chat asks the runtime for no model: it may still be starting.
    assert!(room.stage.log().asked_models.is_empty());

    chats.choose_model(id, "chosen:latest").unwrap();
    assert_eq!(
        chats.open(Some(id)).unwrap().chosen_model.as_deref(),
        Some("chosen:latest")
    );
    chats.pin_model(id, Some("pinned:latest")).unwrap();
    assert_eq!(
        chats.open(Some(id)).unwrap().pinned_model.as_deref(),
        Some("pinned:latest")
    );
}

#[test]
fn choosing_or_pinning_is_refused_while_an_answer_is_written() {
    let room = Room::new("choicebusy");
    let chats = room.chats();
    let id = room.session();
    room.stage
        .plays([Does::Say("half"), Does::Wait, Does::Done(None)]);
    let answer = chats.send(id, "go".into()).unwrap();
    room.hears(answer, "half");

    for result in [
        chats.choose_model(id, "x:latest"),
        chats.pin_model(id, Some("x:latest")),
        chats.pin_model(id, None),
    ] {
        assert_eq!(kind(result), ErrorKind::Busy);
    }
    assert!(
        Store::open(&room.db())
            .unwrap()
            .chosen_model()
            .unwrap()
            .is_none()
    );
    assert_eq!(chats.open(Some(id)).unwrap().pinned_model, None);

    // Nor from another chat: the answer holds the one loaded model.
    let other = room.session();
    for result in [
        chats.check_model_change(other),
        chats.choose_model(other, "x:latest"),
        chats.pin_model(other, Some("x:latest")),
    ] {
        assert_eq!(kind(result), ErrorKind::Busy);
    }
    chats.stop(id, answer);
    chats.check_model_change(other).unwrap();
}

#[test]
fn a_pinned_or_chosen_model_that_is_gone_sends_nothing() {
    for pinned in [true, false] {
        let room = Room::new(if pinned { "gone-pin" } else { "gone-choice" });
        let id = room.session();
        {
            let mut store = Store::open(&room.db()).unwrap();
            if pinned {
                store.pin_model(SessionId(id), Some("gone:latest")).unwrap();
            } else {
                store.set_chosen_model(Some("gone:latest")).unwrap();
            }
        }
        let room_desk = room.desk();
        let chats = Chats::new(Desk {
            engine: Box::new(|wanted| {
                let wanted = wanted.expect("the chat passes its saved model");
                Err(format!("{wanted} is missing from Ollama on this PC"))
            }),
            ..room_desk
        })
        .unwrap();
        let error = chats.send(id, "hi".into()).unwrap_err();
        assert_eq!(error.kind, ErrorKind::NoModel);
        assert!(error.message.contains("gone:latest"), "{error}");
        assert!(room.saved(id).is_empty());
    }
}

#[test]
fn the_chosen_machine_is_kept_until_the_owner_takes_it_back() {
    let room = Room::new("machine");
    let chats = room.chats();
    assert_eq!(chats.machine().unwrap(), None);
    let chosen = ChosenMachine {
        id: "n1".into(),
        name: "box".into(),
    };
    chats.set_machine(Some(&chosen)).unwrap();
    drop(chats);
    let chats = room.chats();
    assert_eq!(chats.machine().unwrap(), Some(chosen));
    chats.set_machine(None).unwrap();
    assert_eq!(chats.machine().unwrap(), None);
}
