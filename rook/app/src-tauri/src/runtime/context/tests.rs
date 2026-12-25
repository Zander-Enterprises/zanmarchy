//! The search for a model's context against the stand-in Ollama. It starts no
//! process.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::engines::chosen;
use crate::runtime::Config;
use crate::runtime::locality::{Endpoint, Loopback};
use crate::runtime::testing::{self, FakeOllama, model_info};

const CHAT: &str = "qwen3.5:4b-q4_K_M";
const OTHER: &str = "qwen3.5:9b-q4_K_M";
const LEAST: u32 = 16_384;
const MOST: u32 = 131_072;
/// Just past the time after which a size the card set is looked at again.
const AN_HOUR: u64 = 3601;

fn model(most: u32) -> Value {
    json!({"show": {"details": {"format": "gguf"}, "model_info": model_info(most)}})
}

/// A runtime with an Ollama that has `catalog` and holds `loaded`.
fn bench_with(catalog: BTreeMap<String, Value>, loaded: &[&str]) -> (Arc<Runtime>, FakeOllama) {
    let stand = testing::ollama(catalog, loaded, false);
    let mut config = Config::from_env();
    config.ollama = Endpoint::parse(&stand.fake.addr.to_string(), ollama::DEFAULT_PORT);
    config.comfyui.addr = Loopback::port(1);
    (Arc::new(Runtime::new(config)), stand)
}

fn bench(most: u32) -> (Arc<Runtime>, FakeOllama) {
    bench_with(BTreeMap::from([(CHAT.into(), model(most))]), &[])
}

fn fit(runtime: &Runtime) -> Result<u32, RuntimeError> {
    let fitted = runtime.fit_context(CHAT, LEAST, None, &|| false);
    fitted.map(|fitted| fitted.context)
}

/// The bodies of the requests to `path` so far.
fn posted(stand: &FakeOllama, path: &str) -> Vec<Value> {
    let start = format!("POST {path} ");
    let requests = stand.fake.requests.lock().unwrap();
    requests
        .iter()
        .filter_map(|request| request.strip_prefix(&start))
        .map(|body| serde_json::from_str(body).unwrap())
        .collect()
}

/// The `num_ctx` of each entry made so far.
fn asked(stand: &FakeOllama) -> Vec<u64> {
    let created = posted(stand, "/api/create").into_iter();
    created
        .map(|body| body["parameters"]["num_ctx"].as_u64().unwrap())
        .collect()
}

fn loads(stand: &FakeOllama) -> usize {
    let generated = posted(stand, "/api/generate").into_iter();
    generated.filter(|body| body["keep_alive"] == "5m").count()
}

fn loaded(stand: &FakeOllama) -> Vec<String> {
    stand.loaded.lock().unwrap().clone()
}

fn unload_all(stand: &FakeOllama) {
    stand.loaded.lock().unwrap().clear();
}

fn set_card(stand: &FakeOllama, fits: u32) {
    stand.card.lock().unwrap().fits = fits;
}

/// As if `secs` had passed since the size was found.
fn later(runtime: &Runtime, secs: u64) {
    runtime.age_context(CHAT, Duration::from_secs(secs));
}

fn refusal(result: Result<u32, RuntimeError>) -> String {
    match result {
        Err(RuntimeError::Refused(why)) => why.to_string(),
        other => panic!("not refused: {other:?}"),
    }
}

/// The first try is `first`. No size is more than twice one that fitted, or
/// than the least there may be; `before` is one that fitted earlier, which may
/// also be asked for again.
fn bounded(stand: &FakeOllama, first: u32, before: Option<u32>) {
    let tries = stand.tries.lock().unwrap().clone();
    assert_eq!(tries.first().map(|t| t.0), Some(first), "{tries:?}");
    let mut fitted = 0;
    for (at, &(asked, fits)) in tries.iter().enumerate() {
        let allowed = match (at, before) {
            (0, Some(before)) => asked <= 2 * before,
            _ => asked <= LEAST.max(2 * fitted) || Some(asked) == before,
        };
        assert!(allowed, "{tries:?}");
        if fits {
            fitted = fitted.max(asked);
        }
    }
}

/// `found` is the largest size there is room for, to within one step.
fn near(found: Result<u32, RuntimeError>, best: u32) {
    match found {
        Ok(got) => assert!(got <= best && best - got <= STEP, "{got} of {best}"),
        Err(why) => assert!(best < LEAST, "{best}: {why}"),
    }
}

#[test]
fn the_size_doubles_up_to_the_most_a_model_takes() {
    let (runtime, stand) = bench(MOST);
    let chat = || chosen::for_chat(&runtime, Some(CHAT));
    assert_eq!(chat().max_message, LEAST as usize);
    assert!(!chat().measured);

    assert_eq!(fit(&runtime), Ok(MOST));

    assert_eq!(asked(&stand), [16_384, 32_768, 65_536, 131_072]);
    let entry = entry_name(CHAT);
    assert_eq!(
        posted(&stand, "/api/create").last(),
        Some(&json!({
            "model": entry, "from": CHAT, "license": mark(CHAT),
            "parameters": {"num_ctx": MOST}, "stream": false,
        }))
    );
    assert_eq!(loads(&stand), 4);
    assert_eq!(loaded(&stand), [entry]);
    // The chat's longest message follows.
    assert_eq!(chat().max_message, MOST as usize);
    assert!(
        chat().too_long().ends_with("128 KiB"),
        "{}",
        chat().too_long()
    );
}

#[test]
fn the_largest_size_that_fits_is_narrowed_down_to() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 50_000);

    assert_eq!(fit(&runtime), Ok(49_152));

    // The last try didn't fit, so the entry is made again as it did.
    assert_eq!(
        asked(&stand),
        [16_384, 32_768, 65_536, 49_152, 57_344, 53_248, 49_152]
    );
    assert_eq!(loads(&stand), 7);
    assert_eq!(loaded(&stand), [entry_name(CHAT)]);
}

#[test]
fn a_model_is_asked_for_no_more_than_it_takes() {
    let (runtime, stand) = bench(20_000);
    assert_eq!(fit(&runtime), Ok(20_000));
    assert_eq!(asked(&stand), [16_384, 20_000]);

    let (runtime, stand) = bench(LEAST);
    assert_eq!(fit(&runtime), Ok(LEAST));
    assert_eq!(asked(&stand), [16_384]);
}

#[test]
fn no_size_asked_for_is_more_than_twice_one_that_fitted() {
    let cards = [
        0,
        8_000,
        16_384,
        17_000,
        24_576,
        40_000,
        65_536,
        100_000,
        u32::MAX,
    ];
    for most in [LEAST, 20_000, 40_960, MOST, 2 * MOST] {
        for fits in cards {
            let (runtime, stand) = bench(most);
            set_card(&stand, fits);
            let found = fit(&runtime);
            bounded(&stand, LEAST, None);
            near(found, fits.min(most));
        }
    }
}

#[test]
fn a_remembered_size_is_tried_first_and_the_bound_still_holds() {
    for before in [20_000, 50_000, u32::MAX] {
        for after in [8_000, 17_000, 50_000, 90_000, u32::MAX] {
            let (runtime, stand) = bench(MOST);
            set_card(&stand, before);
            let known = fit(&runtime).unwrap();
            set_card(&stand, after);
            unload_all(&stand);
            later(&runtime, AN_HOUR);
            stand.tries.lock().unwrap().clear();
            let found = fit(&runtime);
            // One step more where the card set the size.
            let first = if known < MOST { known + STEP } else { known };
            bounded(&stand, first, Some(known));
            near(found, after.min(MOST));
        }
    }
}

#[test]
fn every_other_model_is_unloaded_before_a_load() {
    let catalog = BTreeMap::from([(CHAT.into(), model(MOST)), (OTHER.into(), model(MOST))]);
    let (runtime, stand) = bench_with(catalog, &[OTHER]);
    assert_eq!(fit(&runtime), Ok(MOST));
    assert_eq!(loaded(&stand), [entry_name(CHAT)]);
    let requests = stand.fake.requests.lock().unwrap();
    let at = |wanted: &str| requests.iter().position(|r| r.contains(wanted)).unwrap();
    assert!(at("\"keep_alive\":0") < at("\"keep_alive\":\"5m\""));
}

#[test]
fn without_room_for_the_least_there_is_no_chat() {
    // Too small a card, and none that Ollama uses.
    for (fits, on_card) in [(8_000, "3072 of its 4096"), (0, "0 of its 4096")] {
        let (runtime, stand) = bench(MOST);
        set_card(&stand, fits);
        let why = refusal(fit(&runtime));
        // Also for a PC without a card, which reads the same from Ollama.
        let no_card = "Ollama has no graphics card to use";
        for part in [CHAT, "16384", on_card, "smaller model", no_card] {
            assert!(why.contains(part), "{part}: {why}");
        }
        // Nothing larger is tried, and what didn't fit isn't left loaded.
        assert_eq!(asked(&stand), [16_384]);
        assert_eq!(loaded(&stand), [""; 0]);
        assert_eq!(runtime.context_of(CHAT), None);
    }
}

#[test]
fn a_name_without_its_tag_has_the_size_found_for_it() {
    let catalog = BTreeMap::from([("plain:latest".into(), model(MOST))]);
    let (runtime, _stand) = bench_with(catalog, &[]);
    let fitted = runtime.fit_context("plain", LEAST, None, &|| false);
    assert_eq!(fitted.unwrap().context, MOST);
    let chat = chosen::for_chat(&runtime, Some("plain"));
    assert_eq!((chat.max_message, chat.measured), (MOST as usize, true));
}

/// Ollama takes both spellings for one model, so the entry Rook made for one is
/// its own for the other.
#[test]
fn rooks_own_entry_is_known_whatever_capitals_ask_for_the_model() {
    let (runtime, _stand) = bench(MOST);
    assert_eq!(fit(&runtime), Ok(MOST));
    let capitals = CHAT.to_ascii_uppercase();
    let again = runtime.fit_context(&capitals, LEAST, None, &|| false);
    assert_eq!(again.unwrap().context, MOST);
}

#[test]
fn a_model_that_takes_less_than_the_least_is_not_loaded() {
    let (runtime, stand) = bench(8192);
    let why = refusal(fit(&runtime));
    assert!(why.contains("at most 8192"), "{why}");
    assert_eq!(asked(&stand), [0u64; 0]);
    assert_eq!(loads(&stand), 0);
}

#[test]
fn the_size_ollama_reports_counts_but_never_more_than_asked() {
    let reporting = |context, fits| {
        let (runtime, stand) = bench(MOST);
        let mut card = stand.card.lock().unwrap();
        (card.fits, card.reports) = (fits, Some(context));
        drop(card);
        (fit(&runtime), asked(&stand), loaded(&stand))
    };
    // Less than asked: the model gets no more, so the search ends there.
    let (answer, asks, _) = reporting(20_000, u32::MAX);
    assert_eq!((answer, asks), (Ok(20_000), vec![16_384, 32_768]));
    assert_eq!(reporting(500_000, u32::MAX).0, Ok(MOST));
    // Also after a try that didn't fit.
    let (answer, asks, _) = reporting(70_000, 100_000);
    assert_eq!(answer, Ok(70_000));
    assert_eq!(asks, [16_384, 32_768, 65_536, 131_072, 98_304]);
    // Too few already for the smallest try.
    let (answer, asks, held) = reporting(8000, u32::MAX);
    let why = refusal(answer);
    assert!(why.contains("only 8000 tokens"), "{why}");
    assert_eq!((asks, held), (vec![16_384], vec![]));
}

#[test]
fn a_size_found_before_costs_one_load_or_none() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 50_000);
    assert_eq!(fit(&runtime), Ok(49_152));

    assert_eq!(fit(&runtime), Ok(49_152));
    assert_eq!(loads(&stand), 7, "a loaded model was loaded again");

    unload_all(&stand);
    assert_eq!(fit(&runtime), Ok(49_152));
    assert_eq!(loads(&stand), 8);
    assert_eq!(asked(&stand).last(), Some(&49_152));
}

#[test]
fn a_size_that_stops_fitting_is_searched_again_below_it() {
    let (runtime, stand) = bench(MOST);
    assert_eq!(fit(&runtime), Ok(MOST));
    set_card(&stand, 40_000);
    unload_all(&stand);

    assert_eq!(fit(&runtime), Ok(36_864));

    // The remembered size first, then from the least upwards.
    assert_eq!(
        asked(&stand)[4..],
        [131_072, 16_384, 32_768, 65_536, 49_152, 40_960, 36_864]
    );
    assert_eq!(runtime.context_of(CHAT), Some(36_864));
}

#[test]
fn a_size_that_led_nowhere_is_not_tried_first_again() {
    // The least itself is what's remembered in the second round.
    for before in [u32::MAX, 17_000] {
        let (runtime, stand) = bench(MOST);
        set_card(&stand, before);
        fit(&runtime).unwrap();
        let made = asked(&stand).len();
        let known = u64::from(runtime.context_of(CHAT).unwrap());
        set_card(&stand, 8_000);
        unload_all(&stand);

        refusal(fit(&runtime));

        // The least is not tried twice.
        let tried = asked(&stand)[made..].to_vec();
        match known == u64::from(LEAST) {
            true => assert_eq!(tried, [16_384]),
            false => assert_eq!(tried, [known, 16_384]),
        }
        assert_eq!(runtime.context_of(CHAT), None);
        refusal(fit(&runtime));
        assert_eq!(asked(&stand).last(), Some(&16_384));
    }
}

#[test]
fn a_size_the_card_set_is_tried_for_more_after_an_hour() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 50_000);
    assert_eq!(fit(&runtime), Ok(49_152));
    set_card(&stand, u32::MAX);

    // Not yet.
    unload_all(&stand);
    later(&runtime, AN_HOUR - 61);
    assert_eq!(fit(&runtime), Ok(49_152));
    assert_eq!(loads(&stand), 8);

    later(&runtime, 61);
    // And not while the model is still loaded.
    assert_eq!(fit(&runtime), Ok(49_152));
    assert_eq!(loads(&stand), 8);

    unload_all(&stand);
    assert_eq!(fit(&runtime), Ok(MOST));
    // One step more first, then the climb.
    assert_eq!(asked(&stand)[8..], [53_248, 106_496, 131_072]);

    // The model set this size, so there is nothing more to look for.
    later(&runtime, AN_HOUR);
    unload_all(&stand);
    assert_eq!(fit(&runtime), Ok(MOST));
    assert_eq!(loads(&stand), 12);
}

#[test]
fn a_look_at_an_unchanged_card_costs_two_loads() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 50_000);
    assert_eq!(fit(&runtime), Ok(49_152));
    // The second round shows that the look gave the size a fresh hour.
    for _ in 0..2 {
        later(&runtime, AN_HOUR);
        unload_all(&stand);
        let made = loads(&stand);
        assert_eq!(fit(&runtime), Ok(49_152));
        assert_eq!(asked(&stand)[asked(&stand).len() - 2..], [53_248, 49_152]);
        assert_eq!(loads(&stand), made + 2);

        unload_all(&stand);
        assert_eq!(fit(&runtime), Ok(49_152));
        assert_eq!(loads(&stand), made + 3);
    }
}

#[test]
fn a_held_size_is_loaded_again_and_never_looked_past() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 50_000);
    assert_eq!(fit(&runtime), Ok(49_152));
    set_card(&stand, u32::MAX);
    let held = |context| {
        later(&runtime, AN_HOUR);
        unload_all(&stand);
        let fitted = runtime.fit_context(CHAT, LEAST, Some(context), &|| false);
        fitted.map(|fitted| fitted.context)
    };

    assert_eq!(held(49_152), Ok(49_152));
    assert_eq!(asked(&stand).last(), Some(&49_152));
    // Another size than the remembered one leaves that as it is.
    assert_eq!(held(LEAST), Ok(LEAST));
    assert_eq!(asked(&stand).last(), Some(&16_384));
    assert_eq!(runtime.context_of(CHAT), Some(49_152));

    // One that no longer fits is searched below, and that is remembered.
    set_card(&stand, 20_000);
    assert_eq!(held(49_152), Ok(LEAST));
    assert_eq!(runtime.context_of(CHAT), Some(LEAST));
}

#[test]
fn a_failure_before_rook_loaded_anything_unloads_nothing() {
    let catalog = BTreeMap::from([(CHAT.into(), model(8192)), (OTHER.into(), model(MOST))]);
    let (runtime, stand) = bench_with(catalog, &[OTHER]);
    refusal(fit(&runtime));
    assert_eq!(loaded(&stand), [OTHER]);
    assert_eq!(posted(&stand, "/api/generate"), [] as [Value; 0]);
}

#[test]
fn a_size_ollama_capped_is_not_tried_for_more() {
    // Capped early on, and capped after a try that didn't fit.
    for (fits, cap) in [(u32::MAX, 30_000), (100_000, 70_000)] {
        let (runtime, stand) = bench(MOST);
        let mut card = stand.card.lock().unwrap();
        (card.fits, card.reports) = (fits, Some(cap));
        drop(card);
        assert_eq!(fit(&runtime), Ok(cap));
        let made = loads(&stand);

        later(&runtime, AN_HOUR);
        unload_all(&stand);

        assert_eq!(fit(&runtime), Ok(cap));
        assert_eq!(loads(&stand), made + 1);
        // The one load is of what Ollama gave, not a step above it.
        assert_eq!(asked(&stand).last(), Some(&u64::from(cap)));
    }
}

#[test]
fn a_size_the_model_set_is_not_tried_for_more() {
    let (runtime, stand) = bench(2 * LEAST);
    assert_eq!(fit(&runtime), Ok(2 * LEAST));
    stand.set_most(CHAT, MOST);
    later(&runtime, AN_HOUR);
    unload_all(&stand);
    assert_eq!(fit(&runtime), Ok(2 * LEAST));
}

#[test]
fn a_size_looked_at_again_that_no_longer_fits_is_searched_below() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 33_000);
    assert_eq!(fit(&runtime), Ok(32_768));
    let made = asked(&stand).len();

    set_card(&stand, 20_000);
    later(&runtime, AN_HOUR);
    unload_all(&stand);

    assert_eq!(fit(&runtime), Ok(LEAST));
    assert_eq!(
        asked(&stand)[made..],
        [36_864, 32_768, 16_384, 24_576, 20_480, 16_384]
    );
}

#[test]
fn a_size_looked_at_again_is_no_more_than_the_model_takes_now() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 50_000);
    assert_eq!(fit(&runtime), Ok(49_152));
    let made = asked(&stand).len();

    stand.set_most(CHAT, 32_768);
    later(&runtime, AN_HOUR);
    unload_all(&stand);

    assert_eq!(fit(&runtime), Ok(32_768));
    assert_eq!(asked(&stand)[made..], [32_768]);
}

#[test]
fn a_size_that_shrank_again_and_again_grows_back() {
    let (runtime, stand) = bench(MOST);
    for (fits, got) in [
        (100_000, 98_304),
        (40_000, 36_864),
        (17_000, 16_384),
        // Within the hour the small size stays.
        (u32::MAX, 16_384),
    ] {
        set_card(&stand, fits);
        unload_all(&stand);
        assert_eq!(fit(&runtime), Ok(got), "{fits}");
    }
    later(&runtime, AN_HOUR);
    unload_all(&stand);
    assert_eq!(fit(&runtime), Ok(MOST));
}

#[test]
fn a_load_ollama_refuses_counts_as_too_large() {
    let (runtime, stand) = bench(MOST);
    stand.card.lock().unwrap().loads = 30_000;
    assert_eq!(fit(&runtime), Ok(28_672));

    let (runtime, stand) = bench(MOST);
    stand.card.lock().unwrap().loads = 0;
    let why = refusal(fit(&runtime));
    assert!(why.contains("requires more memory"), "{why}");
}

#[test]
fn a_load_answered_with_503_is_not_taken_for_too_large() {
    let (runtime, stand) = bench(MOST);
    stand.card.lock().unwrap().load_answers = Some(503);
    let answer = fit(&runtime);
    assert!(
        matches!(answer, Err(RuntimeError::NotReady(_))),
        "{answer:?}"
    );
    assert_eq!(loads(&stand), 1);
    assert_eq!(runtime.context_of(CHAT), None);
}

#[test]
fn an_entry_that_cant_be_made_is_an_error() {
    let (runtime, stand) = bench(MOST);
    stand.card.lock().unwrap().create_answers = Some(500);
    let answer = fit(&runtime);
    assert!(
        matches!(&answer, Err(RuntimeError::Protocol(m)) if m.contains("/api/create")),
        "{answer:?}"
    );
    assert_eq!(loads(&stand), 0);
    assert_eq!(runtime.context_of(CHAT), None);
}

#[test]
fn a_model_that_has_left_ollama_is_never_made_from() {
    let (runtime, stand) = bench(MOST);
    assert_eq!(fit(&runtime), Ok(MOST));
    unload_all(&stand);
    stand.catalog.lock().unwrap().remove(CHAT);

    let why = refusal(fit(&runtime));

    assert!(why.contains("no longer in Ollama"), "{why}");
    assert_eq!(asked(&stand).len(), 4, "Ollama would have downloaded it");
}

#[test]
fn the_entry_is_made_from_the_name_as_the_catalog_spells_it() {
    let listed = "Qwen3.5:4B-Q4_K_M";
    let (runtime, stand) = bench_with(BTreeMap::from([(listed.into(), model(LEAST))]), &[]);
    assert_eq!(fit(&runtime), Ok(LEAST));
    assert_eq!(posted(&stand, "/api/create")[0]["from"], listed);
}

#[test]
fn an_ollama_that_stops_halfway_is_an_error_and_nothing_is_kept() {
    // At the very first load, during the search, and at its last load.
    for after in [0, 3, 6] {
        let (runtime, stand) = bench(MOST);
        let mut card = stand.card.lock().unwrap();
        (card.fits, card.stops_after) = (50_000, Some(after));
        drop(card);
        let answer = fit(&runtime);
        assert!(
            matches!(
                answer,
                Err(RuntimeError::Protocol(_) | RuntimeError::NotRunning(_))
            ),
            "{answer:?}"
        );
        assert_eq!(runtime.context_of(CHAT), None);
    }
}

#[test]
fn an_ollama_that_stops_does_not_make_rook_forget_a_size() {
    let (runtime, stand) = bench(MOST);
    assert_eq!(fit(&runtime), Ok(MOST));
    unload_all(&stand);
    stand.card.lock().unwrap().stops_after = Some(4);
    fit(&runtime).unwrap_err();
    assert_eq!(runtime.context_of(CHAT), Some(MOST));
}

#[test]
fn room_that_changes_before_the_last_load_is_refused() {
    let (runtime, stand) = bench(MOST);
    let mut card = stand.card.lock().unwrap();
    (card.fits, card.shrinks) = (50_000, Some((6, 0)));
    drop(card);
    let why = refusal(fit(&runtime));
    assert!(why.contains("changed while Rook measured"), "{why}");
    assert_eq!(loaded(&stand), [""; 0]);
    assert_eq!(runtime.context_of(CHAT), None);
}

#[test]
fn an_entry_rook_did_not_make_is_left_alone() {
    let entry = entry_name(CHAT);
    let marked = |mark: String| {
        let mut theirs = model(MOST);
        theirs["show"]["license"] = format!("A licence\n{mark}").into();
        theirs
    };
    let cases = [
        (entry.clone(), model(MOST)),
        (entry.clone(), marked(mark(OTHER))),
        // Ollama takes this for the same name.
        (entry.to_ascii_uppercase(), model(MOST)),
    ];
    for (name, theirs) in cases {
        let catalog = BTreeMap::from([(CHAT.into(), model(MOST)), (name.clone(), theirs.clone())]);
        let (runtime, stand) = bench_with(catalog, &[]);
        let why = refusal(fit(&runtime));
        assert!(why.contains("was not made by Rook"), "{why}");
        assert_eq!(posted(&stand, "/api/create"), [] as [Value; 0]);
        assert_eq!(stand.catalog.lock().unwrap()[&name], theirs);
    }

    // Rook's own is made anew.
    let catalog = BTreeMap::from([(CHAT.into(), model(MOST)), (entry, marked(mark(CHAT)))]);
    let (runtime, stand) = bench_with(catalog, &[]);
    assert_eq!(fit(&runtime), Ok(MOST));
    assert_eq!(asked(&stand), [16_384, 32_768, 65_536, 131_072]);
}

#[test]
fn an_entry_that_is_not_local_is_never_loaded() {
    let (runtime, stand) = bench(MOST);
    stand.card.lock().unwrap().makes_remote = true;
    let answer = fit(&runtime);
    assert!(
        matches!(answer, Err(RuntimeError::NotLocal(_))),
        "{answer:?}"
    );
    // Not even to unload it.
    assert_eq!(posted(&stand, "/api/generate"), [] as [Value; 0]);
}

#[test]
fn an_ended_request_loads_nothing_and_leaves_nothing_loaded() {
    let (runtime, stand) = bench(MOST);
    let answer = runtime.fit_context(CHAT, LEAST, None, &|| true);
    assert_eq!(answer, Err(RuntimeError::TurnNotWanted));
    assert_eq!(asked(&stand), [0u64; 0]);

    // Ended after the first load.
    let asks = Cell::new(0);
    let ended = || asks.replace(asks.get() + 1) > 0;
    let answer = runtime.fit_context(CHAT, LEAST, None, &ended);
    assert_eq!(answer, Err(RuntimeError::TurnNotWanted));
    assert_eq!(loads(&stand), 1);
    assert_eq!(loaded(&stand), [""; 0]);
    assert_eq!(runtime.context_of(CHAT), None);
}

/// A model that takes `MOST`, fitted once, so that its entry is loaded.
fn fitted() -> (Arc<Runtime>, FakeOllama) {
    let catalog = BTreeMap::from([(CHAT.into(), model(MOST)), (OTHER.into(), model(MOST))]);
    let (runtime, stand) = bench_with(catalog, &[]);
    assert_eq!(fit(&runtime), Ok(MOST));
    (runtime, stand)
}

#[test]
fn a_loaded_model_is_looked_at_again() {
    // Another chat's model has joined it.
    let (runtime, stand) = fitted();
    stand.loaded.lock().unwrap().push(OTHER.into());
    assert_eq!(fit(&runtime), Ok(MOST));
    assert_eq!(loaded(&stand), [entry_name(CHAT)]);
    assert_eq!(loads(&stand), 4);

    // Ollama has it with another context now.
    let (runtime, stand) = fitted();
    stand.card.lock().unwrap().reports = Some(20_000);
    assert_eq!(fit(&runtime), Ok(20_000));
    assert_eq!(runtime.context_of(CHAT), Some(20_000));

    // It is no longer all on the card, and a new load is no better.
    let (runtime, stand) = fitted();
    stand.card.lock().unwrap().ps_says = Some(("size_vram", json!(1)));
    let why = refusal(fit(&runtime));
    assert!(why.contains("graphics card"), "{why}");

    // Its entry has come to be served from another machine.
    let (runtime, stand) = fitted();
    stand
        .catalog
        .lock()
        .unwrap()
        .get_mut(&entry_name(CHAT))
        .unwrap()["catalog"] = json!({"remote_model": "far:120b"});
    let answer = fit(&runtime);
    assert!(
        matches!(answer, Err(RuntimeError::NotLocal(_))),
        "{answer:?}"
    );
}

#[test]
fn a_size_below_what_is_asked_now_is_not_reused() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 20_000);
    assert_eq!(fit(&runtime), Ok(LEAST));
    let answer = runtime.fit_context(CHAT, 2 * LEAST, None, &|| false);
    let why = refusal(answer.map(|fitted| fitted.context));
    assert!(why.contains("room for 32768"), "{why}");
}

#[test]
fn an_ollama_that_does_not_say_where_a_model_is_is_refused() {
    let saying = |said| {
        let (runtime, stand) = bench(MOST);
        stand.card.lock().unwrap().ps_says = Some(said);
        (fit(&runtime), loaded(&stand))
    };
    for said in [
        ("context_length", Value::Null),
        ("size", Value::Null),
        ("size", json!(0)),
    ] {
        let (answer, held) = saying(said);
        assert!(
            matches!(&answer, Err(RuntimeError::Protocol(m)) if m.contains("how much context")),
            "{answer:?}"
        );
        assert_eq!(held, [""; 0]);
    }
    // Nothing is on the card unless Ollama says so.
    let why = refusal(saying(("size_vram", Value::Null)).0);
    assert!(why.contains("0 of its 4096"), "{why}");

    let (runtime, stand) = bench(MOST);
    stand.card.lock().unwrap().forgets = true;
    let answer = fit(&runtime);
    assert!(
        matches!(&answer, Err(RuntimeError::Protocol(m)) if m.contains("did not stay loaded")),
        "{answer:?}"
    );
}

#[test]
fn an_ollama_that_does_not_say_a_length_is_refused() {
    let unsaid = json!({"show": {"details": {"format": "gguf"}, "model_info": {}}});
    let (runtime, stand) = bench_with(BTreeMap::from([(CHAT.into(), unsaid)]), &[]);
    let answer = fit(&runtime);
    assert!(
        matches!(&answer, Err(RuntimeError::Protocol(m)) if m.contains("how long")),
        "{answer:?}"
    );
    assert_eq!(loads(&stand), 0);
}

#[test]
fn each_model_gets_a_name_ollama_takes() {
    let long = format!("hf.co/Some-Org/{}:Q4_K_M", "long".repeat(40));
    let sources = [CHAT, "a/b:c", "a-b:c", "a/b-c", &long];
    let names = sources.map(entry_name);
    for (at, name) in names.iter().enumerate() {
        let (model, tag) = name.split_once(':').unwrap();
        assert!(model.starts_with("rook-") && model.len() <= 80, "{name}");
        assert!(
            model
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c)),
            "{name}"
        );
        assert_eq!(tag, "latest");
        assert!(!names[..at].contains(name), "{name} twice");
    }
    assert_eq!(entry_name("Tiny:Latest"), entry_name("tiny:latest"));
}
