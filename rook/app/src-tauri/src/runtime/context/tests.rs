//! The search for a model's context against the stand-in Ollama. It starts no
//! process.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

mod kept;

use super::*;
use crate::engines::chosen;
use crate::runtime::Config;
use crate::runtime::locality::{Endpoint, Loopback};
use crate::runtime::testing::{self, FakeOllama, model_info};

const CHAT: &str = "qwen3.5:4b-q4_K_M";
const OTHER: &str = "qwen3.5:9b-q4_K_M";
const GIB: u64 = 1 << 30;
const LEAST: u32 = 16_384;
const MOST: u32 = 131_072;
/// Just past the time after which a size the room set is looked at again.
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
    config.meminfo = testing::meminfo(64 * GIB);
    // Nothing is kept between these tests' runtimes; see `kept`.
    config.data = None;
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

/// `found` is the largest size there is room for, to within one step, or the
/// least, slowly, where the card has no room for that.
fn near(found: Result<u32, RuntimeError>, best: u32) {
    let got = found.unwrap();
    match best < LEAST {
        true => assert_eq!(got, LEAST),
        false => assert!(got <= best && best - got <= STEP, "{got} of {best}"),
    }
}

#[test]
fn the_best_model_is_loaded_at_start_with_all_the_context_that_fits() {
    let (runtime, stand) = bench(MOST);
    assert_eq!(runtime.warm_up(&["other"], None, LEAST), Ok(()));
    assert_eq!(runtime.context_of(CHAT), Some(MOST));
    assert_eq!(*stand.loaded.lock().unwrap(), [entry_name(CHAT)]);
}

#[test]
fn the_chosen_model_is_loaded_at_start_instead_of_the_best_one() {
    let catalog = BTreeMap::from([(CHAT.into(), model(MOST)), (OTHER.into(), model(MOST))]);
    let (runtime, stand) = bench_with(catalog, &[]);
    assert_eq!(runtime.warm_up(&[CHAT], Some(OTHER), LEAST), Ok(()));
    assert_eq!(*stand.loaded.lock().unwrap(), [entry_name(OTHER)]);
}

#[test]
fn a_chosen_model_that_is_gone_is_not_replaced_at_start() {
    let (runtime, stand) = bench(MOST);
    assert_eq!(runtime.warm_up(&[], Some("gone:latest"), LEAST), Ok(()));
    assert!(stand.loaded.lock().unwrap().is_empty());
}

#[test]
fn opening_rook_takes_the_card_from_no_other_program() {
    let catalog = || BTreeMap::from([(CHAT.into(), model(MOST)), (OTHER.into(), model(MOST))]);
    let (runtime, stand) = bench_with(catalog(), &[OTHER]);
    assert_eq!(runtime.warm_up(&[], None, LEAST), Ok(()));
    assert_eq!(*stand.loaded.lock().unwrap(), [OTHER]);

    let comfyui = testing::comfyui();
    let stand = testing::ollama(catalog(), &[], false);
    let mut config = Config::from_env();
    config.ollama = Endpoint::parse(&stand.fake.addr.to_string(), ollama::DEFAULT_PORT);
    config.comfyui.addr = comfyui.addr;
    config.data = None;
    assert_eq!(Runtime::new(config).warm_up(&[], None, LEAST), Ok(()));
    assert!(stand.loaded.lock().unwrap().is_empty());
}

#[test]
fn loading_at_start_waits_for_its_turn() {
    let (runtime, stand) = bench(MOST);
    let turn = runtime.free_turn().unwrap();
    std::thread::scope(|scope| {
        let warm_up = scope.spawn(|| runtime.warm_up(&[], None, LEAST));
        while runtime.waited.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(stand.loaded.lock().unwrap().is_empty());
        drop(turn);
        assert_eq!(warm_up.join().unwrap(), Ok(()));
    });
    assert_eq!(*stand.loaded.lock().unwrap(), [entry_name(CHAT)]);
}

#[test]
fn nothing_is_loaded_at_start_once_rook_is_closing() {
    let (runtime, stand) = bench(MOST);
    runtime.stop_all();
    assert_eq!(
        runtime.warm_up(&[], None, LEAST),
        Err(RuntimeError::Exiting)
    );
    assert!(stand.loaded.lock().unwrap().is_empty());
}

#[test]
fn the_size_doubles_up_to_the_most_a_model_takes() {
    let (runtime, stand) = bench(MOST);
    let chat = || chosen::for_chat(&runtime, Some(CHAT)).unwrap();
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
            // One step more where the room set the size.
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

fn is_slow(runtime: &Runtime, held: Option<u32>) -> (u32, bool) {
    let fitted = runtime.fit_context(CHAT, LEAST, held, &|| false).unwrap();
    (fitted.context, fitted.slow)
}

fn free(runtime: &Runtime, bytes: u64) {
    testing::set_free_memory(&runtime.config.meminfo, bytes);
}

#[test]
fn without_room_on_the_card_the_least_is_used_slowly() {
    // Too small a card, and none that Ollama uses, as on a PC without one.
    for fits in [8_000, 0] {
        let (runtime, stand) = bench(MOST);
        set_card(&stand, fits);

        assert_eq!(is_slow(&runtime, None), (LEAST, true));

        // Nothing larger is tried, and it stays loaded to answer.
        assert_eq!(asked(&stand), [16_384]);
        assert_eq!(loaded(&stand), [entry_name(CHAT)]);
        assert_eq!(runtime.context_of(CHAT), Some(LEAST));
        // Loaded, it is used as it is, also for a server that holds the size.
        for held in [None, Some(LEAST)] {
            assert_eq!(is_slow(&runtime, held), (LEAST, true));
        }
        assert_eq!(loads(&stand), 1);
        // Unloaded, it costs one load, still at the least, also once a size the
        // card set would be looked past again.
        unload_all(&stand);
        later(&runtime, AN_HOUR);
        assert_eq!(is_slow(&runtime, None), (LEAST, true));
        assert_eq!(asked(&stand), [16_384, 16_384]);
    }
}

#[test]
fn a_slow_model_given_fewer_tokens_at_a_later_load_is_refused() {
    // Still partly on the card, and with room for all of it again.
    for fits in [8_000, u32::MAX] {
        let (runtime, stand) = bench(MOST);
        set_card(&stand, 8_000);
        assert_eq!(is_slow(&runtime, None), (LEAST, true));
        let mut card = stand.card.lock().unwrap();
        (card.fits, card.reports) = (fits, Some(12_000));
        drop(card);
        unload_all(&stand);

        let why = refusal(fit(&runtime));
        assert!(why.contains("only 12000 tokens"), "{why}");
        let asked = asked(&stand);
        assert!(asked.iter().all(|&size| size == 16_384), "{asked:?}");
    }
}

#[test]
fn the_slow_way_asks_for_the_least_even_where_a_larger_size_is_cut_to_it() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 50_000);
    assert_eq!(fit(&runtime), Ok(49_152));
    let mut card = stand.card.lock().unwrap();
    (card.fits, card.reports) = (8_000, Some(LEAST));
    drop(card);
    unload_all(&stand);

    assert_eq!(is_slow(&runtime, None), (LEAST, true));
    assert_eq!(asked(&stand).last(), Some(&16_384));
}

#[test]
fn a_model_that_fits_is_not_slow() {
    let (runtime, _stand) = bench(MOST);
    assert_eq!(is_slow(&runtime, None), (MOST, false));
    assert_eq!(is_slow(&runtime, Some(LEAST)), (LEAST, false));
}

#[test]
fn a_slow_model_is_fast_again_once_the_card_has_room() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 8_000);
    assert_eq!(is_slow(&runtime, None), (LEAST, true));
    set_card(&stand, 50_000);

    // Ollama has let it go: the next load finds it whole, and looks higher.
    unload_all(&stand);
    assert_eq!(is_slow(&runtime, None), (49_152, false));
    assert_eq!(runtime.context_of(CHAT), Some(49_152));
}

#[test]
fn a_slow_model_reloaded_onto_the_card_is_measured_before_any_larger_size() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 8_000);
    assert_eq!(is_slow(&runtime, None), (LEAST, true));
    set_card(&stand, MOST);
    // As OpenCode's own request would, after Ollama let the model go.
    runtime.ollama.load(&entry_name(CHAT)).unwrap();
    // Enough for the least as it will be measured, and for no larger size.
    free(&runtime, 8 * GIB + GIB / 2);
    assert_eq!(is_slow(&runtime, None), (LEAST, false));
    // No larger size was loaded on the files' size alone.
    let asked = asked(&stand);
    assert!(asked.iter().all(|&size| size == 16_384), "{asked:?}");
}

#[test]
fn a_slow_model_measured_before_climbs_from_where_it_is_loaded() {
    let (runtime, stand) = bench(MOST);
    assert_eq!(fit(&runtime), Ok(MOST));
    set_card(&stand, 8_000);
    unload_all(&stand);
    assert_eq!(is_slow(&runtime, None), (LEAST, true));
    set_card(&stand, MOST);
    runtime.ollama.load(&entry_name(CHAT)).unwrap();
    let before = asked(&stand).len();
    assert_eq!(is_slow(&runtime, None), (MOST, false));
    // The least isn't loaded again.
    assert_eq!(asked(&stand)[before], 32_768);
}

#[test]
fn a_model_still_loaded_is_not_measured_against_a_tag_pulled_since() {
    let (runtime, stand) = bench(MOST);
    assert_eq!(fit(&runtime), Ok(MOST));
    stand.catalog.lock().unwrap().get_mut(CHAT).unwrap()["catalog"] = json!({"size": 2 * GIB});
    // Still loaded: the old entry, of 4 GiB of files.
    assert_eq!(fit(&runtime), Ok(MOST));
    // 2 GiB of files now, 4 for the context as measured, and 4 stay free.
    free(&runtime, 10 * GIB);
    unload_all(&stand);
    assert_eq!(fit(&runtime), Ok(MOST));
}

#[test]
fn a_server_that_holds_the_slow_size_keeps_it_when_the_card_has_room() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 8_000);
    assert_eq!(is_slow(&runtime, None), (LEAST, true));
    set_card(&stand, u32::MAX);
    unload_all(&stand);

    // The same server: fast, at the size it was started for.
    assert_eq!(is_slow(&runtime, Some(LEAST)), (LEAST, false));
    // The next server gets more.
    assert_eq!(is_slow(&runtime, None), (MOST, false));
}

#[test]
fn a_model_that_stopped_fitting_at_all_is_slow() {
    for held in [None, Some(MOST)] {
        let (runtime, stand) = bench(MOST);
        assert_eq!(fit(&runtime), Ok(MOST));
        set_card(&stand, 8_000);
        unload_all(&stand);

        assert_eq!(is_slow(&runtime, held), (LEAST, true));
        assert_eq!(asked(&stand)[4..], [131_072, 16_384]);
    }
}

#[test]
fn a_model_that_would_fit_is_refused_where_memory_is_short() {
    let (runtime, stand) = bench(MOST);
    // The stand-in's models take 4 GiB, and 4 more stay for the desktop.
    free(&runtime, 8 * GIB - 1024);

    let why = refusal(fit(&runtime));

    for part in [
        CHAT,
        "8.0 GiB of it free",
        "7.9 GiB is free",
        "Close programs",
    ] {
        assert!(why.contains(part), "{part}: {why}");
    }
    assert_eq!(loads(&stand), 0);
    assert_eq!(loaded(&stand), [""; 0]);
    assert_eq!(runtime.context_of(CHAT), None);
    // A first load goes by the files, so it is tried. Loaded, it is seen to
    // take 0.5 GiB more, and that isn't free.
    free(&runtime, 8 * GIB);
    let why = refusal(fit(&runtime));
    assert!(why.contains("8.5 GiB of it free"), "{why}");
    assert_eq!(asked(&stand), [16_384]);
    assert_eq!(loaded(&stand), [""; 0]);
    // Enough for the least as it was measured; a larger size takes more.
    free(&runtime, 8 * GIB + GIB / 2);
    assert_eq!(fit(&runtime), Ok(LEAST));
}

#[test]
fn a_remembered_size_that_memory_no_longer_takes_gives_way_to_the_least() {
    // For a new server, and one that holds the size.
    for held in [None, Some(MOST)] {
        let (runtime, stand) = bench(MOST);
        assert_eq!(fit(&runtime), Ok(MOST));
        unload_all(&stand);
        // What the least was measured to take fits, with the desktop. What the
        // model took at `MOST` doesn't, nor what a size above the least is taken
        // to need.
        free(&runtime, 8 * GIB + GIB / 2);

        assert_eq!(is_slow(&runtime, held), (LEAST, false));

        assert_eq!(asked(&stand)[4..], [16_384, 16_384]);
        assert_eq!(runtime.context_of(CHAT), Some(LEAST));

        // A little less, and the least is refused too.
        unload_all(&stand);
        free(&runtime, 8 * GIB + GIB / 2 - 1024);
        let again = runtime.fit_context(CHAT, LEAST, held, &|| false);
        let why = refusal(again.map(|fitted| fitted.context));
        assert!(why.contains("8.5 GiB of it free"), "{why}");
        assert_eq!(loaded(&stand), [""; 0]);
    }
}

#[test]
fn the_least_size_needs_what_it_was_measured_to_take_beyond_the_files() {
    // It takes no more than the least, with 17 GiB of files.
    let (runtime, stand) = bench(LEAST);
    stand.catalog.lock().unwrap().get_mut(CHAT).unwrap()["catalog"] = json!({"size": 17 * GIB});
    assert_eq!(fit(&runtime), Ok(LEAST));
    // Measured again, it takes 23 GiB: the later look counts.
    stand.card.lock().unwrap().beside = 11 * GIB / 2;
    unload_all(&stand);
    assert_eq!(fit(&runtime), Ok(LEAST));
    unload_all(&stand);

    // The files and the desktop fit. What it takes does not.
    free(&runtime, 22 * GIB);
    let why = refusal(fit(&runtime));
    for part in ["27.0 GiB of it free", "22.0 GiB is free"] {
        assert!(why.contains(part), "{part}: {why}");
    }
    assert_eq!(loaded(&stand), [""; 0]);

    // Just what it takes and the desktop.
    free(&runtime, 27 * GIB - 1024);
    refusal(fit(&runtime));
    free(&runtime, 27 * GIB);
    assert_eq!(fit(&runtime), Ok(LEAST));
}

#[test]
fn a_figure_from_a_larger_size_is_not_scaled_down_for_the_least() {
    let (runtime, stand) = bench(MOST);
    // Twice the least is the fewest tokens measured: 1 GiB beyond the files.
    let twice = runtime.fit_context(CHAT, 2 * LEAST, None, &|| false);
    assert_eq!(twice.unwrap().context, MOST);
    unload_all(&stand);

    // Scaled down, the least would take 8.5 GiB with the desktop.
    free(&runtime, 9 * GIB - 1024);
    let why = refusal(fit(&runtime));
    assert!(why.contains("9.0 GiB of it free"), "{why}");
    free(&runtime, 9 * GIB);
    assert_eq!(fit(&runtime), Ok(2 * LEAST));
}

#[test]
fn what_is_taken_beyond_the_files_is_never_estimated_low() {
    let took = Took {
        context: 3,
        files: 0,
        beyond: 10,
    };
    // Fewer tokens: as measured.
    assert_eq!(took.beyond_at(1), 10);
    // 13 and a third is 14.
    assert_eq!(took.beyond_at(4), 14);
    // Twice the most there is stays the most.
    let took = Took {
        context: 1,
        files: 0,
        beyond: u64::MAX,
    };
    assert_eq!(took.beyond_at(2), u64::MAX);
}

#[test]
fn a_need_too_large_to_count_is_refused() {
    let (runtime, stand) = bench(LEAST);
    // Half a GiB short of the most there is.
    stand.card.lock().unwrap().beside = u64::MAX - 5 * GIB;
    assert_eq!(fit(&runtime), Ok(LEAST));
    unload_all(&stand);
    // Larger files since: with what was measured, more than the most there is.
    stand.catalog.lock().unwrap().get_mut(CHAT).unwrap()["catalog"] = json!({"size": 8 * GIB});

    let why = refusal(fit(&runtime));

    assert!(why.contains("was not loaded"), "{why}");
    assert_eq!(loaded(&stand), [""; 0]);
}

#[test]
fn a_search_stops_at_the_last_size_memory_takes() {
    let (runtime, stand) = bench(MOST);
    // 4 GiB of files, 2 more at 65,536, and 4 for the desktop.
    free(&runtime, 10 * GIB);
    assert_eq!(fit(&runtime), Ok(65_536));
    assert_eq!(asked(&stand), [16_384, 32_768, 65_536, 65_536]);

    // After an hour a step more is tried, which memory doesn't take.
    later(&runtime, AN_HOUR);
    unload_all(&stand);
    assert_eq!(fit(&runtime), Ok(65_536));
    assert_eq!(asked(&stand)[4..], [65_536]);
}

#[test]
fn a_remembered_size_needs_what_it_took_and_the_reserve_free_exactly() {
    let (runtime, stand) = bench(MOST);
    assert_eq!(fit(&runtime), Ok(MOST));
    // It took 8 GiB, and 4 stay for the desktop.
    free(&runtime, 12 * GIB);
    unload_all(&stand);
    assert_eq!(fit(&runtime), Ok(MOST));
    assert_eq!(asked(&stand)[4..], [131_072]);

    free(&runtime, 12 * GIB - 1024);
    unload_all(&stand);
    assert_eq!(fit(&runtime), Ok(126_976));
}

#[test]
fn a_size_never_measured_is_checked_by_the_files_alone() {
    let (runtime, _stand) = bench(MOST);
    free(&runtime, 8 * GIB);
    assert_eq!(is_slow(&runtime, Some(MOST)), (MOST, false));
}

#[test]
fn a_size_below_the_one_measured_needs_all_that_one_took() {
    let (runtime, stand) = bench(MOST);
    assert_eq!(fit(&runtime), Ok(MOST));
    unload_all(&stand);
    // 32,768 takes 5 GiB, but 8 were measured at `MOST`, and that isn't shrunk.
    free(&runtime, 10 * GIB);
    assert_eq!(is_slow(&runtime, Some(32_768)), (28_672, false));
}

#[test]
fn a_report_that_doesnt_count_the_context_keeps_the_least() {
    let (runtime, stand) = bench(MOST);
    // Just the files' size, whatever the context.
    stand.card.lock().unwrap().ps_says = Some(("size", json!(4 * GIB)));
    assert_eq!(fit(&runtime), Ok(LEAST));
    assert_eq!(asked(&stand), [16_384, 16_384]);
}

#[test]
fn a_model_pulled_again_with_larger_files_needs_them_beside_what_the_context_took() {
    let (runtime, stand) = bench(MOST);
    assert_eq!(fit(&runtime), Ok(MOST));
    stand.catalog.lock().unwrap().get_mut(CHAT).unwrap()["catalog"] = json!({"size": 8 * GIB});
    // 8 GiB of files now, 4 for the context as measured, and 4 stay free.
    free(&runtime, 16 * GIB - 1024);
    unload_all(&stand);
    assert_eq!(fit(&runtime), Ok(126_976));
}

#[test]
fn a_model_pulled_again_with_smaller_files_is_loaded_at_the_least() {
    let (runtime, stand) = bench(LEAST);
    assert_eq!(fit(&runtime), Ok(LEAST));
    stand.catalog.lock().unwrap().get_mut(CHAT).unwrap()["catalog"] = json!({"size": 2 * GIB});
    // 2 GiB of files now, 4 stay free. With the old 0.5 GiB figure the check
    // refuses; by the files alone it fits.
    free(&runtime, 6 * GIB);
    unload_all(&stand);
    assert_eq!(fit(&runtime), Ok(LEAST));
}

#[test]
fn a_measurement_after_a_smaller_pull_replaces_the_old_one() {
    let (runtime, stand) = bench(MOST);
    assert_eq!(fit(&runtime), Ok(MOST));
    stand.catalog.lock().unwrap().get_mut(CHAT).unwrap()["catalog"] = json!({"size": 2 * GIB});
    // Measured again at 32,768: 1 GiB beyond 2 GiB of files, and 4 stay free.
    free(&runtime, 7 * GIB);
    unload_all(&stand);
    let again = runtime.fit_context(CHAT, 2 * LEAST, None, &|| false);
    assert_eq!(again.map(|fitted| fitted.context), Ok(2 * LEAST));
    unload_all(&stand);

    // The new 1 GiB figure counts at 16,384 too, not the old 0.5 GiB.
    free(&runtime, 6 * GIB + GIB / 2);
    let why = refusal(fit(&runtime));
    assert!(why.contains("7.0 GiB of it free"), "{why}");

    // With the old files' size back, the old 0.5 GiB figure doesn't return.
    stand.catalog.lock().unwrap().get_mut(CHAT).unwrap()["catalog"] = json!({"size": 4 * GIB});
    free(&runtime, 9 * GIB - GIB / 4);
    let why = refusal(fit(&runtime));
    assert!(why.contains("9.0 GiB of it free"), "{why}");
}

#[test]
fn a_model_pulled_again_with_smaller_files_starts_measuring_at_the_least() {
    let (runtime, stand) = bench(MOST);
    assert_eq!(fit(&runtime), Ok(MOST));
    stand.catalog.lock().unwrap().get_mut(CHAT).unwrap()["catalog"] = json!({"size": 2 * GIB});
    // 2 GiB of files now, 4 for the context at `MOST`, and 4 stay free.
    free(&runtime, 10 * GIB);
    unload_all(&stand);
    let made = asked(&stand).len();
    let fitted = fit(&runtime);
    assert_eq!(asked(&stand)[made], 16_384);
    assert_eq!(fitted, Ok(MOST));
}

#[test]
fn a_held_size_after_a_smaller_pull_searches_without_its_old_limit() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 32_768);
    assert_eq!(fit(&runtime), Ok(32_768));
    stand.catalog.lock().unwrap().get_mut(CHAT).unwrap()["catalog"] = json!({"size": 2 * GIB});
    set_card(&stand, u32::MAX);
    // 2 GiB of files, 4 for the context at `MOST`, and 4 stay free.
    free(&runtime, 10 * GIB);
    unload_all(&stand);
    assert_eq!(is_slow(&runtime, Some(32_768)), (MOST, false));
}

#[test]
fn a_look_above_after_a_smaller_pull_searches_without_the_old_limit() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 50_000);
    assert_eq!(fit(&runtime), Ok(49_152));
    stand.catalog.lock().unwrap().get_mut(CHAT).unwrap()["catalog"] = json!({"size": 2 * GIB});
    set_card(&stand, u32::MAX);
    free(&runtime, 10 * GIB);
    later(&runtime, AN_HOUR);
    unload_all(&stand);
    let made = asked(&stand).len();
    let fitted = fit(&runtime);
    assert_eq!(asked(&stand)[made], 16_384);
    assert_eq!(fitted, Ok(MOST));
}

#[test]
fn a_look_above_the_least_after_a_smaller_pull_starts_a_fresh_search() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 20_000);
    assert_eq!(fit(&runtime), Ok(LEAST));
    stand.catalog.lock().unwrap().get_mut(CHAT).unwrap()["catalog"] = json!({"size": 2 * GIB});
    set_card(&stand, MOST);
    free(&runtime, 10 * GIB);
    later(&runtime, AN_HOUR);
    unload_all(&stand);
    assert_eq!(fit(&runtime), Ok(MOST));
}

#[test]
fn a_slow_model_loaded_again_after_a_smaller_pull_measures_it_anew() {
    let (runtime, stand) = bench(MOST);
    assert_eq!(fit(&runtime), Ok(MOST));
    set_card(&stand, 8_000);
    unload_all(&stand);
    assert_eq!(is_slow(&runtime, None), (LEAST, true));
    stand.catalog.lock().unwrap().get_mut(CHAT).unwrap()["catalog"] = json!({"size": 2 * GIB});
    set_card(&stand, MOST);
    // As OpenCode's own request would, after Ollama let the model go.
    runtime.ollama.load(&entry_name(CHAT)).unwrap();
    free(&runtime, 10 * GIB);
    assert_eq!(is_slow(&runtime, None), (MOST, false));
}

#[test]
fn files_that_get_smaller_during_a_search_start_it_afresh() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 33_000);
    // Just before 32,768 is loaded again, as nothing larger fitted.
    let search = [16_384, 32_768, 65_536, 49_152, 40_960, 36_864];
    let pull = || {
        if asked(&stand) == search {
            let mut catalog = stand.catalog.lock().unwrap();
            catalog.get_mut(CHAT).unwrap()["catalog"] = json!({"size": 2 * GIB});
        }
        false
    };
    let fitted = runtime.fit_context(CHAT, LEAST, None, &pull).unwrap();
    assert_eq!((fitted.context, fitted.slow), (32_768, false));
    assert_eq!(asked(&stand)[..6], search);
    assert_eq!(asked(&stand)[6], 16_384);
}

/// A search on a card with room for 32,768 that has only `left` bytes of memory
/// free once its last larger size is being tried.
fn short_before_the_last_load(left: u64) -> (Result<u32, RuntimeError>, Vec<u64>) {
    let (runtime, stand) = bench(MOST);
    let meminfo = runtime.config.meminfo.clone();
    let done = AtomicUsize::new(0);
    let mut card = stand.card.lock().unwrap();
    card.fits = 33_000;
    card.on_load = Some(Box::new(move || {
        if done.fetch_add(1, Ordering::SeqCst) == 5 {
            testing::set_free_memory(&meminfo, left);
        }
    }));
    drop(card);
    (fit(&runtime), asked(&stand))
}

#[test]
fn what_a_try_off_the_card_took_is_not_kept() {
    // Just what 32,768 took, and the reserve. The larger tries took more.
    let (answer, asked) = short_before_the_last_load(9 * GIB);
    assert_eq!(answer, Ok(32_768));
    assert_eq!(
        asked,
        [16_384, 32_768, 65_536, 49_152, 40_960, 36_864, 32_768]
    );
}

#[test]
fn memory_that_runs_short_before_the_last_load_gives_the_least_or_refuses() {
    let (answer, asked) = short_before_the_last_load(9 * GIB - 1024);
    assert_eq!(answer, Ok(LEAST));
    assert_eq!(asked[6..], [16_384]);

    let (answer, asked) = short_before_the_last_load(7 * GIB);
    let why = refusal(answer);
    assert!(why.contains("was not loaded"), "{why}");
    assert_eq!(asked.len(), 6);
}

#[test]
fn a_last_load_at_the_least_that_is_partly_off_the_card_is_slow() {
    let (runtime, stand) = bench(MOST);
    let mut card = stand.card.lock().unwrap();
    (card.fits, card.shrinks) = (20_000, Some((4, 8_000)));
    drop(card);

    assert_eq!(is_slow(&runtime, None), (LEAST, true));

    assert_eq!(asked(&stand), [16_384, 32_768, 24_576, 20_480, 16_384]);
    assert_eq!(loaded(&stand), [entry_name(CHAT)]);
}

#[test]
fn a_held_size_found_slow_is_looked_past_by_the_next_server_at_once() {
    let (runtime, stand) = bench(MOST);
    set_card(&stand, 20_000);
    assert_eq!(fit(&runtime), Ok(LEAST));
    set_card(&stand, 8_000);
    unload_all(&stand);
    assert_eq!(is_slow(&runtime, Some(LEAST)), (LEAST, true));

    set_card(&stand, u32::MAX);
    unload_all(&stand);
    assert_eq!(fit(&runtime), Ok(MOST));
}

/// `create` looks the model up itself: Ollama downloads one it doesn't have.
#[test]
fn no_entry_is_made_from_a_name_that_is_not_in_the_catalog() {
    let (runtime, stand) = bench(MOST);
    let made = runtime
        .ollama
        .create(&entry_name(CHAT), "gone:latest", "A mark", LEAST);
    let why = made.unwrap_err().to_string();
    assert!(why.contains("no longer in Ollama"), "{why}");
    assert_eq!(posted(&stand, "/api/create"), [] as [Value; 0]);
}

#[test]
fn a_load_is_refused_where_the_memory_or_the_size_cant_be_read() {
    let (runtime, stand) = bench(MOST);
    std::fs::remove_file(&runtime.config.meminfo).unwrap();
    let why = refusal(fit(&runtime));
    assert!(why.contains("couldn't read"), "{why}");
    assert_eq!(loads(&stand), 0);

    for size in [json!(null), json!(0)] {
        let mut unsized_model = model(MOST);
        unsized_model["catalog"] = json!({ "size": size });
        let (runtime, stand) = bench_with(BTreeMap::from([(CHAT.into(), unsized_model)]), &[]);
        let why = refusal(fit(&runtime));
        assert!(why.contains("didn't say how large"), "{why}");
        assert_eq!(loads(&stand), 0);
    }
}

#[test]
fn every_reload_checks_the_memory_and_a_loaded_model_needs_no_more() {
    // Fast and slow, for a new server and one that holds its size.
    for fits in [u32::MAX, 8_000] {
        for hold in [false, true] {
            let (runtime, stand) = bench(MOST);
            set_card(&stand, fits);
            let (context, slow) = is_slow(&runtime, None);
            let held = hold.then_some(context);
            free(&runtime, GIB);

            // Still loaded: nothing more is taken.
            assert_eq!(is_slow(&runtime, held), (context, slow));
            let made = loads(&stand);
            unload_all(&stand);
            let again = runtime.fit_context(CHAT, LEAST, held, &|| false);
            let why = refusal(again.map(|fitted| fitted.context));
            assert!(why.contains("was not loaded"), "{why}");
            assert_eq!(loads(&stand), made);
            // The size wasn't tried, so it stays: a long message still goes.
            assert_eq!(runtime.context_of(CHAT), Some(context));

            // With memory free again, the next message works.
            free(&runtime, 64 * GIB);
            assert_eq!(is_slow(&runtime, held), (context, slow));
        }
    }
}

#[test]
fn a_name_without_its_tag_has_the_size_found_for_it() {
    let catalog = BTreeMap::from([("plain:latest".into(), model(MOST))]);
    let (runtime, _stand) = bench_with(catalog, &[]);
    let fitted = runtime.fit_context("plain", LEAST, None, &|| false);
    assert_eq!(fitted.unwrap().context, MOST);
    let chat = chosen::for_chat(&runtime, Some("plain")).unwrap();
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
    // Also partly on the card: too few is not the slow way.
    let (answer, asks, held) = reporting(8000, 4000);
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
        stand.card.lock().unwrap().loads = 8_000;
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

    // It is no longer all on the card, and a new load is no better: slow.
    let (runtime, stand) = fitted();
    stand.card.lock().unwrap().ps_says = Some(("size_vram", json!(1)));
    assert_eq!(is_slow(&runtime, None), (LEAST, true));
    assert_eq!(asked(&stand)[4..], [u64::from(MOST), u64::from(LEAST)]);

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
    let fitted = runtime.fit_context(CHAT, 2 * LEAST, None, &|| false);
    let fitted = fitted.unwrap();
    assert_eq!((fitted.context, fitted.slow), (2 * LEAST, true));
}

#[test]
fn what_ollama_does_not_say_about_a_model_is_never_taken_as_fitting() {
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
    // Nothing is on the card unless Ollama says so, so it is slow.
    let (runtime, stand) = bench(MOST);
    stand.card.lock().unwrap().ps_says = Some(("size_vram", Value::Null));
    assert_eq!(is_slow(&runtime, None), (LEAST, true));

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

mod second;
