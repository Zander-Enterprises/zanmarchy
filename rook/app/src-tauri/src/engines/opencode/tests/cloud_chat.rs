//! A cloud chat from end to end (#253): the chat, the cloud adapter, the
//! stand-in OpenCode and a real relay. The gateway and the keyring are
//! stand-ins.

use std::io::Read;
use std::sync::{Arc, Mutex};

use super::*;
use crate::cloud::client::{CloudError, MODEL};
use crate::cloud::key::KeyError;
use crate::cloud::relay::Upstream;
use crate::cloud::testing::{
    KEY, Stand, cut_gateway, gateway, open, open_for, refusing_gateway, unreachable, upstream,
    with_keyring,
};
use crate::store::{SessionId, cloud::identity};

/// A cloud chat in an allowed project.
struct CloudChat {
    bench: Bench,
    scratch: Scratch,
    chats: Chats,
    id: i64,
    /// What the relay of the next start sends with.
    next: Arc<Mutex<Option<Upstream>>>,
    events: Arc<Mutex<Vec<ChatEvent>>>,
}

impl CloudChat {
    fn new(name: &str) -> CloudChat {
        test_wall::require();
        let scratch = Scratch::new(name);
        scratch.file(&scratch.project().join("note.txt"), NOTE);
        let bench = crate::runtime::opencode::tests::cloud::bench_with("", |config| {
            live_in(config, scratch.var(&[]));
        });
        let db = scratch.data().join(store::file::FILE_NAME);
        scratch.file(&db, "");
        let private = fs::Permissions::from_mode(0o700);
        fs::set_permissions(scratch.data(), private).unwrap();
        let mut saved = Store::open(&db).unwrap();
        let project = scratch.project();
        let id = saved
            .create_session(&Folder::Project(project.clone()), "")
            .unwrap();
        saved.set_session_cloud(id, true).unwrap();
        saved
            .allow_cloud(&project, identity(&project).unwrap())
            .unwrap();

        let next: Arc<Mutex<Option<Upstream>>> = Arc::default();
        let events: Arc<Mutex<Vec<ChatEvent>>> = Arc::default();
        let (theirs, told) = (Arc::clone(&next), Arc::clone(&events));
        let runtime = Arc::clone(&bench.runtime);
        let chats = Chats::new(chat::Desk {
            open_store: Box::new(move || Store::open(&db)),
            engine: Box::new(|_| panic!("a cloud chat took an engine of this PC")),
            cloud: Box::new(move |may_send| {
                let next = Arc::clone(&theirs);
                let upstream = move || {
                    let may_send = Arc::clone(&may_send);
                    Upstream {
                        may_send: Box::new(move || may_send()),
                        ..next.lock().unwrap().take().unwrap()
                    }
                };
                chosen::for_cloud(&runtime, Box::new(upstream))
            }),
            var: Box::new(scratch.var(&[])),
            memory_on: Box::new(|| true),
            tell: Box::new(move |event| told.lock().unwrap().push(event.clone())),
            save_every: Duration::ZERO,
            git: Box::new(|| Err("no worktree is made here".into())),
            close_cloud: Box::new(|_| {}),
            stop_cloud: Box::new(|_| {}),
        })
        .unwrap();
        CloudChat {
            bench,
            scratch,
            chats,
            id: id.0,
            next,
            events,
        }
    }

    /// Asks for one read, and returns the answer's number once its card is
    /// open, with the relay of its server running.
    fn asks(&self, upstream: Upstream, fails: bool) -> i64 {
        *self.next.lock().unwrap() = Some(upstream);
        let call = json!({ "tool": "read", "input": { "path": "note.txt" }, "text": "part" });
        let script = json!({ "calls": [call], "fails": fails });
        let answer = self.chats.send(self.id, script.to_string()).unwrap();
        card_of(&self.chats, self.id);
        answer
    }

    /// Sends the relay what its OpenCode would, and returns all it answers.
    fn relay_is_asked(&self) -> String {
        let (relay, token) = self.bench.runtime.cloud_relay_seen().unwrap();
        let mut answer = String::new();
        open(relay, &token).read_to_string(&mut answer).unwrap();
        answer
    }

    fn approves(&self, answer: i64) -> Message {
        let number = card_of(&self.chats, self.id);
        assert!(
            self.chats
                .decide(self.id, answer, number, Decision::Approve)
        );
        ended_answer(&self.chats, self.id)
    }
}

/// Why the answer ended, as it is shown under it.
fn problem(answer: &Message) -> String {
    let problem = answer.problem.as_ref().map(|problem| problem.0.clone());
    problem.unwrap_or_default()
}

/// Each with what the gateway and the keyring do to earn the words.
fn failures() -> Vec<(String, Upstream, Option<Stand>)> {
    let refusals = [
        (401, "any", CloudError::KeyRefused),
        (402, "quota_for_entity_exceeded", CloudError::BudgetSpent),
        (402, "insufficient_funds", CloudError::NoCredit),
        (
            400,
            "no_zdr_providers_available",
            CloudError::NoZeroRetention,
        ),
    ];
    let mut all: Vec<_> = refusals
        .into_iter()
        .map(|(status, kind, why)| {
            let stand = refusing_gateway(status, kind);
            (why.to_string(), upstream(&stand, true), Some(stand))
        })
        .collect();
    let stand = gateway();
    all.push((
        CloudError::Unreachable.to_string(),
        unreachable(upstream(&stand, true)),
        None,
    ));
    for (script, why) in [
        ("exit 1", KeyError::NoKey),
        ("echo locked >&2; exit 1", KeyError::Refused),
    ] {
        let upstream = with_keyring(upstream(&stand, true), script);
        all.push((why.to_string(), upstream, None));
    }
    all
}

#[test]
fn a_failed_cloud_answer_keeps_its_part_and_says_why_in_rooks_words() {
    let cloud = CloudChat::new("cloud-chat-words");
    for (words, upstream, stand) in failures() {
        let answer = cloud.asks(upstream, true);
        cloud.relay_is_asked();
        let ended = cloud.approves(answer);
        assert_eq!(ended.state, State::Failed, "{words}");
        assert_eq!(problem(&ended), words);
        assert!(ended.text.0.contains("part"), "{words}");
        // Once: nothing is tried again.
        if let Some(stand) = stand {
            assert_eq!(stand.seen.lock().unwrap().len(), 1, "{words}");
        }
    }
    let how_to_store = "secret-tool store --label='Rook: AI Gateway key' application rook";
    assert!(KeyError::NoKey.to_string().contains(how_to_store));

    // Nothing was refused, so OpenCode's own failure is what is said.
    let stand = gateway();
    let answer = cloud.asks(upstream(&stand, true), true);
    let ended = cloud.approves(answer);
    assert!(problem(&ended).contains("ended early"), "{ended:?}");

    // The key is in no event and nothing stored. The project's path, which a
    // card shows, is in nothing stored, why an answer failed included.
    let db = cloud.scratch.data().join(store::file::FILE_NAME);
    let saved = Store::open(&db).unwrap();
    let messages = saved.messages(SessionId(cloud.id)).unwrap();
    assert!(messages.iter().all(|message| message.cloud));
    let kept = format!("{messages:?}");
    let told = serde_json::to_string(&*cloud.events.lock().unwrap()).unwrap();
    let project = cloud.scratch.project().display().to_string();
    assert!(!kept.contains(KEY) && !told.contains(KEY), "{kept} {told}");
    assert!(!kept.contains(&project), "{kept}");
}

/// OpenCode may report success for an answer that the relay couldn't give.
#[test]
fn a_refused_or_cut_off_answer_is_not_complete_when_opencode_says_it_is() {
    let cloud = CloudChat::new("cloud-chat-lost");
    let limit = refusing_gateway(402, "quota_for_entity_exceeded");
    let cut = cut_gateway("half");
    for (stand, stream, why) in [
        (limit, false, CloudError::BudgetSpent),
        (cut, true, CloudError::CutShort),
    ] {
        let answer = cloud.asks(upstream(&stand, true), false);
        let (relay, token) = cloud.bench.runtime.cloud_relay_seen().unwrap();
        let mut told = String::new();
        open_for(relay, &token, stream)
            .read_to_string(&mut told)
            .unwrap();
        assert!(told.contains(&why.to_string()), "{told}");
        // A stream is cut after it has begun.
        assert_eq!(told.contains("half"), stream, "{told}");
        let ended = cloud.approves(answer);
        assert_eq!(
            (ended.state, problem(&ended)),
            (State::Failed, why.to_string())
        );
        assert!(ended.text.0.contains("part"), "{why}");
    }
}

#[test]
fn the_relay_of_a_cloud_chat_sends_only_while_its_answer_is_written() {
    let cloud = CloudChat::new("cloud-chat-may");
    let stand = gateway();
    let answer = cloud.asks(upstream(&stand, false), false);
    // The yes is the chat's, whatever the stand-in would have said.
    assert!(cloud.relay_is_asked().contains(" 200 "));
    assert_eq!(stand.seen.lock().unwrap().len(), 1);

    assert!(cloud.chats.stop(cloud.id, answer));
    assert!(cloud.relay_is_asked().contains(" 403 "));
    assert_eq!(stand.seen.lock().unwrap().len(), 1);
}

#[test]
fn a_cloud_answer_is_by_the_pinned_cloud_model() {
    let cloud = CloudChat::new("cloud-chat-model");
    let stand = gateway();
    let answer = cloud.asks(upstream(&stand, true), false);
    // A request that was answered leaves the answer whole.
    assert!(cloud.relay_is_asked().contains(" 200 "));
    let ended = cloud.approves(answer);
    assert_eq!(ended.state, State::Complete);
    assert_eq!(ended.model.as_deref(), Some(MODEL));
    assert!(cloud.bench.ollama.fake.requests.lock().unwrap().is_empty());
}
