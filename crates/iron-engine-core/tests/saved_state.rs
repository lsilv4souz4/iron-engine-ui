#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Saved state that survives a process restart, in release builds.
//! Each test runs on its own thread, so each has its own registry.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::saved_state::{
    self, MemoryStore, SaveMode, SaveOutcome, SavedStateError, SavedStateLimits, SavedStateStore,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// Saves what `register` hands out, as the app of a previous run would.
fn previous_run(store: &MemoryStore, entries: &[(&str, u32, &str)]) {
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut kept = Vec::new();
            for (key, version, text) in entries {
                let text = text.to_string();
                kept.push(
                    saved_state::register(key, *version, move || Some(text.clone()), |_| {})
                        .unwrap(),
                );
            }
            saved_state::open(Some(Arc::new(store.clone())));
            assert_eq!(saved_state::save(SaveMode::Blocking), SaveOutcome::Written);
        });
    });
}

type Seen = Rc<RefCell<Vec<Option<String>>>>;

fn recorder() -> (Seen, impl FnOnce(Option<&str>) + 'static) {
    let seen: Seen = Rc::default();
    let sink = seen.clone();
    (seen, move |text: Option<&str>| {
        sink.borrow_mut().push(text.map(str::to_owned))
    })
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn registered_state_round_trips_through_the_store() {
    let store = MemoryStore::default();
    previous_run(
        &store,
        &[("tabs", 1, "2"), ("query", 3, "rust é bom\nlinha 2")],
    );

    let (tabs, restore_tabs) = recorder();
    let _tabs = saved_state::register("tabs", 1, || None, restore_tabs).unwrap();
    // Registered before the open: nothing is restored yet.
    assert!(tabs.borrow().is_empty());
    saved_state::open(Some(Arc::new(store.clone())));
    assert_eq!(*tabs.borrow(), vec![Some("2".to_owned())]);

    // Registered after the open: restored at once, exactly once.
    let (query, restore_query) = recorder();
    let _query = saved_state::register("query", 3, || None, restore_query).unwrap();
    assert_eq!(
        *query.borrow(),
        vec![Some("rust é bom\nlinha 2".to_owned())]
    );
    // A second open does not restore again.
    saved_state::open(Some(Arc::new(store.clone())));
    assert_eq!(tabs.borrow().len(), 1);
    assert_eq!(saved_state::stats().restored, 2);
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn another_version_or_corrupt_text_restores_nothing_and_is_counted() {
    let store = MemoryStore::default();
    previous_run(&store, &[("a", 1, "x")]);
    let (a, restore_a) = recorder();
    let _a = saved_state::register("a", 2, || None, restore_a).unwrap();
    let (b, restore_b) = recorder();
    let _b = saved_state::register("b", 1, || None, restore_b).unwrap();
    saved_state::open(Some(Arc::new(store)));
    assert_eq!(*a.borrow(), vec![None]);
    assert_eq!(*b.borrow(), vec![None]);
    let stats = saved_state::stats();
    assert_eq!(stats.discarded_version, 1);
    assert_eq!(stats.restored, 0);

    for garbage in [&b"\xff\xfe"[..], b"iron-saved-state/1\n9:abc", b"lixo"] {
        let corrupt = MemoryStore::default();
        corrupt.write(garbage).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let (seen, restore) = recorder();
                let _entry = saved_state::register("a", 1, || None, restore).unwrap();
                saved_state::open(Some(Arc::new(corrupt)));
                assert_eq!(*seen.borrow(), vec![None]);
                assert_eq!(saved_state::stats().discarded_corrupt, 1);
            });
        });
    }
}

#[test]
fn saving_is_deduplicated_and_runs_on_a_worker_in_the_background() {
    let store = MemoryStore::default();
    let value = Rc::new(RefCell::new(String::from("1")));
    let source = value.clone();
    let _entry =
        saved_state::register("n", 1, move || Some(source.borrow().clone()), |_| {}).unwrap();
    assert_eq!(saved_state::save(SaveMode::Blocking), SaveOutcome::NoStore);
    saved_state::open(Some(Arc::new(store.clone())));
    assert_eq!(
        saved_state::save(SaveMode::Background),
        SaveOutcome::Scheduled
    );
    saved_state::flush();
    assert_eq!(
        saved_state::save(SaveMode::Background),
        SaveOutcome::Unchanged
    );
    *value.borrow_mut() = "2".into();
    assert_eq!(
        saved_state::save(SaveMode::Background),
        SaveOutcome::Scheduled
    );
    // The final blocking save at exit wins over any write still queued.
    *value.borrow_mut() = "3".into();
    assert_eq!(saved_state::save(SaveMode::Blocking), SaveOutcome::Written);
    saved_state::flush();
    let text = String::from_utf8(store.contents().unwrap()).unwrap();
    assert!(text.ends_with("1:n1:11:3\n"), "{text:?}");
    let writes = saved_state::stats().writes;
    assert!((2..=3).contains(&writes), "{writes}");
}

#[test]
fn oversized_entries_and_totals_are_refused_and_counted() {
    let store = MemoryStore::default();
    saved_state::set_limits(SavedStateLimits {
        max_entry_bytes: 8,
        max_total_bytes: 64,
    });
    let _big = saved_state::register("big", 1, || Some("x".repeat(9)), |_| {}).unwrap();
    let mut kept = Vec::new();
    for key in ["k1", "k2", "k3", "k4", "k5", "k6"] {
        kept.push(saved_state::register(key, 1, || Some("12345678".into()), |_| {}).unwrap());
    }
    saved_state::open(Some(Arc::new(store.clone())));
    assert_eq!(saved_state::save(SaveMode::Blocking), SaveOutcome::Written);
    let stats = saved_state::stats();
    assert_eq!(stats.refused_entry_size, 1);
    assert!(stats.refused_total_size >= 1, "{stats:?}");
    let text = String::from_utf8(store.contents().unwrap()).unwrap();
    assert!(text.len() <= 64, "{}", text.len());
    assert!(!text.contains("big"));
}

#[test]
fn keys_are_unique_and_valid() {
    let _a = saved_state::register("a", 1, || None, |_| {}).unwrap();
    assert_eq!(
        saved_state::register("a", 1, || None, |_| {}).err(),
        Some(SavedStateError::DuplicateKey)
    );
    assert_eq!(
        saved_state::register("", 1, || None, |_| {}).err(),
        Some(SavedStateError::InvalidKey)
    );
    assert_eq!(
        saved_state::register("a\nb", 1, || None, |_| {}).err(),
        Some(SavedStateError::InvalidKey)
    );
    drop(_a);
    // Dropping the entry frees the key.
    assert!(saved_state::register("a", 1, || None, |_| {}).is_ok());
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn state_not_claimed_this_run_is_kept_and_clear_erases_everything() {
    let store = MemoryStore::default();
    previous_run(&store, &[("later", 1, "kept")]);
    let _now = saved_state::register("now", 1, || Some("v".into()), |_| {}).unwrap();
    saved_state::open(Some(Arc::new(store.clone())));
    assert_eq!(saved_state::save(SaveMode::Blocking), SaveOutcome::Written);
    let text = String::from_utf8(store.contents().unwrap()).unwrap();
    assert!(
        text.contains("5:later") && text.contains("3:now"),
        "{text:?}"
    );

    // Sign out: the stored state and what was not claimed are gone.
    saved_state::clear();
    saved_state::flush();
    assert_eq!(store.contents(), None);
    let (later, restore) = recorder();
    let _later = saved_state::register("later", 1, || None, restore).unwrap();
    assert_eq!(*later.borrow(), vec![None]);
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn a_signal_is_saved_and_restored_with_its_codec() {
    let store = MemoryStore::default();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let tab = Signal::new(4_u32);
            let _e = saved_state::register_signal("tab", 1, &tab).unwrap();
            saved_state::open(Some(Arc::new(store.clone())));
            assert_eq!(saved_state::save(SaveMode::Blocking), SaveOutcome::Written);
        });
    });
    let tab = Signal::new(0_u32);
    let _e = saved_state::register_signal("tab", 1, &tab).unwrap();
    saved_state::open(Some(Arc::new(store.clone())));
    assert_eq!(tab.get_untracked(), 4);

    // Text that does not decode as the type leaves the signal alone.
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _e =
                saved_state::register_signal("tab", 2, &Signal::new(String::from("x"))).unwrap();
            saved_state::open(Some(Arc::new(store.clone())));
            assert_eq!(saved_state::save(SaveMode::Blocking), SaveOutcome::Written);
        });
    });
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let tab = Signal::new(9_u32);
            let _e = saved_state::register_signal("tab", 2, &tab).unwrap();
            saved_state::open(Some(Arc::new(store.clone())));
            assert_eq!(tab.get_untracked(), 9);
            assert_eq!(saved_state::stats().discarded_corrupt, 1);
        });
    });
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads per-thread state; every wasm test shares one thread"
)]
fn a_failing_store_is_counted_and_retried() {
    #[derive(Default)]
    struct Broken;
    impl SavedStateStore for Broken {
        fn read(&self) -> Result<Option<Vec<u8>>, String> {
            Err("disk gone".into())
        }
        fn write(&self, _: &[u8]) -> Result<(), String> {
            Err("disk gone".into())
        }
        fn clear(&self) -> Result<(), String> {
            Err("disk gone".into())
        }
    }
    let (seen, restore) = recorder();
    let _e = saved_state::register("a", 1, || Some("1".into()), restore).unwrap();
    saved_state::open(Some(Arc::new(Broken)));
    assert_eq!(*seen.borrow(), vec![None]);
    assert!(matches!(
        saved_state::save(SaveMode::Blocking),
        SaveOutcome::Failed(_)
    ));
    // Not marked as written: the next save tries again.
    assert!(matches!(
        saved_state::save(SaveMode::Blocking),
        SaveOutcome::Failed(_)
    ));
    let stats = saved_state::stats();
    assert_eq!(stats.read_failures, 1);
    assert_eq!(stats.write_failures, 2);
}
