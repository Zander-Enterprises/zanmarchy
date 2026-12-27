//! Two local models at once: the owner's second model beside the chat's.

use super::*;

const SECOND: &str = OTHER;

/// A card that holds `shared` tokens in all, with a second model chosen.
fn pair(shared: u32) -> (Runtime, FakeOllama) {
    let catalog = BTreeMap::from([(CHAT.into(), model(MOST)), (SECOND.into(), model(MOST))]);
    let (runtime, stand) = bench_with(catalog, &[]);
    let mut runtime = Arc::into_inner(runtime).unwrap();
    runtime.config.second_model = Some(SECOND.into());
    share(&stand, shared);
    (runtime, stand)
}

fn share(stand: &FakeOllama, tokens: u32) {
    let mut card = stand.card.lock().unwrap();
    (card.shared, card.fits) = (tokens, tokens);
}

fn both_are_loaded(stand: &FakeOllama) {
    let mut names = loaded(stand);
    names.sort();
    let mut both = [entry_name(SECOND), entry_name(CHAT)];
    both.sort();
    assert_eq!(names, both);
}

/// How often `entry` was loaded, or kept loaded for longer.
fn loads_of(stand: &FakeOllama, entry: &str) -> usize {
    let generated = posted(stand, "/api/generate").into_iter();
    let loads = generated.filter(|body| body["keep_alive"] == "5m");
    loads.filter(|body| body["model"] == entry).count()
}

fn chat_loads(stand: &FakeOllama) -> usize {
    loads_of(stand, &entry_name(CHAT))
}

fn hold(runtime: &Runtime, held: u32) -> (u32, bool) {
    is_slow(runtime, Some(held))
}

#[test]
fn the_chat_model_takes_the_room_the_second_one_leaves() {
    let (runtime, stand) = pair(80_000);
    near(fit(&runtime), 80_000 - LEAST);
    both_are_loaded(&stand);
}

#[test]
fn a_pair_that_is_loaded_is_not_loaded_again() {
    let (runtime, stand) = pair(80_000);
    let found = fit(&runtime).unwrap();
    let before = chat_loads(&stand);
    assert_eq!(fit(&runtime), Ok(found));
    assert_eq!(hold(&runtime, found), (found, false));
    assert_eq!(chat_loads(&stand), before);
}

#[test]
fn a_pair_that_does_not_fit_leaves_the_card_to_the_chat_model() {
    // One token short of both at the least.
    let (runtime, stand) = pair(2 * LEAST - 1);
    near(fit(&runtime), 2 * LEAST - 1);
    assert_eq!(loaded(&stand), [entry_name(CHAT)]);
}

#[test]
fn a_pair_fits_with_exactly_the_least_for_both() {
    let (runtime, stand) = pair(2 * LEAST);
    assert_eq!(fit(&runtime), Ok(LEAST));
    both_are_loaded(&stand);
}

#[test]
fn a_pair_that_did_not_fit_is_tried_again_only_after_an_hour() {
    let (runtime, stand) = pair(2 * LEAST - 1);
    let found = fit(&runtime).unwrap();
    share(&stand, 80_000);
    let before = chat_loads(&stand);
    assert_eq!(fit(&runtime), Ok(found));
    assert_eq!(chat_loads(&stand), before);

    runtime.age_pairs(Duration::from_secs(AN_HOUR));
    fit(&runtime).unwrap();
    both_are_loaded(&stand);
}

#[test]
fn a_second_model_that_was_unloaded_comes_back_without_loading_the_chats_again() {
    let (runtime, stand) = pair(80_000);
    let found = fit(&runtime).unwrap();
    let second = entry_name(SECOND);
    stand.loaded.lock().unwrap().retain(|name| *name != second);
    let before = chat_loads(&stand);
    assert_eq!(hold(&runtime, found), (found, false));
    assert_eq!(chat_loads(&stand), before);
    both_are_loaded(&stand);
}

#[test]
fn a_server_keeps_its_size_where_the_second_model_does_not_fit_beside_it() {
    let (runtime, stand) = pair(80_000);
    assert_eq!(hold(&runtime, 80_000), (80_000, false));
    assert_eq!(loaded(&stand), [entry_name(CHAT)]);
    // Known now, so the next message in that conversation loads nothing.
    let before = chat_loads(&stand);
    assert_eq!(hold(&runtime, 80_000), (80_000, false));
    assert_eq!(chat_loads(&stand), before);
    // A new conversation gets a size that leaves room for both.
    near(fit(&runtime), 80_000 - LEAST);
    both_are_loaded(&stand);
}

#[test]
fn a_second_model_loaded_with_another_size_is_made_smaller() {
    let (runtime, stand) = pair(80_000);
    let alone = runtime.fit_context(SECOND, LEAST, None, &|| false).unwrap();
    assert!(alone.context > LEAST);
    assert_eq!(loaded(&stand), [entry_name(SECOND)]);
    near(fit(&runtime), 80_000 - LEAST);
    both_are_loaded(&stand);
}

#[test]
fn a_second_model_that_cant_be_used_is_never_loaded_and_never_costs_a_chat() {
    let remote = json!({"catalog": {"remote_model": "far:120b"}});
    for (name, added) in [
        ("missing:latest", None),
        ("far:latest", Some(("far:latest".to_string(), remote))),
        // An entry with the name Rook needs, which Rook didn't make.
        (SECOND, Some((entry_name(SECOND), model(MOST)))),
    ] {
        let (mut runtime, stand) = pair(80_000);
        runtime.config.second_model = Some(name.into());
        if let Some((name, entry)) = added {
            stand.catalog.lock().unwrap().insert(name, entry);
        }
        near(fit(&runtime), 80_000);
        assert_eq!(loaded(&stand), [entry_name(CHAT)], "{name}");
        let asked = posted(&stand, "/api/generate").into_iter();
        let mut loads = asked.filter(|body| body["keep_alive"] == "5m");
        assert!(
            loads.all(|body| body["model"] == entry_name(CHAT)),
            "{name}"
        );
    }
}

#[test]
fn without_a_second_model_or_with_the_chats_own_one_model_is_loaded() {
    for second in [None, Some(CHAT.to_uppercase())] {
        let (mut runtime, stand) = pair(80_000);
        runtime.config.second_model = second;
        near(fit(&runtime), 80_000);
        assert_eq!(loaded(&stand), [entry_name(CHAT)]);
    }
}

#[test]
fn a_chat_that_ended_loads_neither_model() {
    let (runtime, stand) = pair(80_000);
    let ended = runtime.fit_context(CHAT, LEAST, None, &|| true);
    assert_eq!(ended, Err(RuntimeError::TurnNotWanted));
    assert_eq!(chat_loads(&stand), 0);
}

#[test]
fn a_chat_that_ends_while_the_second_model_loads_is_not_loaded() {
    let (runtime, stand) = pair(80_000);
    let ended = || loads(&stand) > 0;
    let answer = runtime.fit_context(CHAT, LEAST, None, &ended);
    assert_eq!(answer, Err(RuntimeError::TurnNotWanted));
    assert_eq!(loaded(&stand), [entry_name(SECOND)]);

    // One that is partly in ordinary memory doesn't stay there.
    let (runtime, stand) = pair(80_000);
    stand.card.lock().unwrap().spills = Some(entry_name(SECOND));
    let ended = || loads(&stand) > 0;
    let answer = runtime.fit_context(CHAT, LEAST, None, &ended);
    assert_eq!(answer, Err(RuntimeError::TurnNotWanted));
    assert_eq!(loaded(&stand), [""; 0]);
}

#[test]
fn a_chat_that_ends_just_before_the_second_model_loads_loads_nothing() {
    let (runtime, stand) = pair(80_000);
    let asks = Cell::new(0);
    let ended = || asks.replace(asks.get() + 1) > 0;
    let answer = runtime.fit_context(CHAT, LEAST, None, &ended);
    assert_eq!(answer, Err(RuntimeError::TurnNotWanted));
    assert_eq!(loads(&stand), 0);
}

#[test]
fn each_message_keeps_the_second_model_loaded_for_longer() {
    let (runtime, stand) = pair(80_000);
    let found = fit(&runtime).unwrap();
    let before = loads_of(&stand, &entry_name(SECOND));
    hold(&runtime, found);
    assert!(loads_of(&stand, &entry_name(SECOND)) > before);
}

#[test]
fn a_model_gets_the_whole_card_again_once_the_second_one_is_gone() {
    let (runtime, stand) = pair(80_000);
    let paired = fit(&runtime).unwrap();
    assert_eq!(runtime.context_of(CHAT), Some(paired));
    stand.catalog.lock().unwrap().remove(SECOND);
    // The conversation keeps its size, and a new one gets all there is.
    assert_eq!(hold(&runtime, paired), (paired, false));
    assert_eq!(runtime.context_of(CHAT), Some(paired));
    let alone = fit(&runtime);
    assert_eq!(runtime.context_of(CHAT), alone.clone().ok());
    near(alone, 80_000);
    assert_eq!(loaded(&stand), [entry_name(CHAT)]);
}

#[test]
fn a_failed_request_to_keep_the_second_model_does_not_part_the_pair() {
    let (runtime, stand) = pair(80_000);
    let found = fit(&runtime).unwrap();
    stand.card.lock().unwrap().load_answers = Some(500);
    assert_eq!(hold(&runtime, found), (found, false));
    both_are_loaded(&stand);
}

#[test]
fn a_second_model_that_disappears_does_not_unload_the_chats() {
    let (mut runtime, stand) = pair(80_000);
    runtime.config.second_model = None;
    let alone = fit(&runtime).unwrap();
    runtime.config.second_model = Some("missing:latest".into());
    let before = chat_loads(&stand);
    assert_eq!(fit(&runtime), Ok(alone));
    assert_eq!(chat_loads(&stand), before);
}

#[test]
fn a_pair_that_did_not_fit_is_not_tried_at_the_size_the_server_holds() {
    let (runtime, stand) = pair(2 * LEAST - 1);
    let alone = fit(&runtime).unwrap();
    let before = loads(&stand);
    assert_eq!(hold(&runtime, alone), (alone, false));
    // Nor after an hour: that server has the card for itself.
    runtime.age_pairs(Duration::from_secs(AN_HOUR));
    assert_eq!(hold(&runtime, alone), (alone, false));
    assert_eq!(loads(&stand), before);
}

#[test]
fn a_second_model_partly_off_the_card_is_not_kept() {
    let (runtime, stand) = pair(80_000);
    stand.card.lock().unwrap().spills = Some(entry_name(SECOND));
    near(fit(&runtime), 80_000);
    assert_eq!(loaded(&stand), [entry_name(CHAT)]);
}

#[test]
fn a_second_model_there_is_no_memory_for_is_not_loaded() {
    let (runtime, stand) = pair(80_000);
    let mut large = model(MOST);
    large["catalog"] = json!({"size": 40 * GIB});
    stand.catalog.lock().unwrap().insert(SECOND.into(), large);
    free(&runtime, 20 * GIB);
    near(fit(&runtime), 80_000);
    assert_eq!(loads_of(&stand, &entry_name(SECOND)), 0);
    assert_eq!(loaded(&stand), [entry_name(CHAT)]);
}

#[test]
fn a_second_model_that_takes_less_than_the_least_is_not_loaded() {
    let (runtime, stand) = pair(80_000);
    stand.set_most(SECOND, LEAST - 1);
    near(fit(&runtime), 80_000);
    assert_eq!(loads_of(&stand, &entry_name(SECOND)), 0);
}

#[test]
fn a_loaded_second_entry_that_is_no_longer_local_is_left_out() {
    let (runtime, stand) = pair(80_000);
    fit(&runtime).unwrap();
    let mut catalog = stand.catalog.lock().unwrap();
    let entry = catalog.get_mut(&entry_name(SECOND)).unwrap();
    entry["catalog"] = json!({"remote_model": "far:120b"});
    drop(catalog);
    near(fit(&runtime), 80_000);
    assert_eq!(loaded(&stand), [entry_name(CHAT)]);
}

#[test]
fn an_image_job_unloads_both() {
    let (runtime, stand) = pair(80_000);
    fit(&runtime).unwrap();
    assert_eq!(runtime.before_image_job().map(drop), Ok(()));
    assert!(loaded(&stand).is_empty());
}
