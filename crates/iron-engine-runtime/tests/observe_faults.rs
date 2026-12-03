//! Panics and host errors are kept even while the observer is off.

// Thread pool, blocking and source-reading tests: nothing to run on wasm32,
// which has no threads and no file system.
#![cfg(not(target_arch = "wasm32"))]

#[test]
fn panics_and_recorded_faults_are_kept_while_the_observer_is_off() {
    iron_engine_runtime::observe::clear_faults();
    assert!(!iron_engine_runtime::observe::global().is_enabled());
    iron_engine_runtime::observe::capture_panics();
    iron_engine_runtime::observe::capture_panics(); // idempotent: one hook
                                                    // A real runtime panic (the lints forbid `panic!` itself).
    let caught = std::panic::catch_unwind(|| 1u32 / std::hint::black_box(0u32));
    assert!(caught.is_err());
    iron_engine_runtime::observe::record_fault(
        "js_error",
        "closure invoked recursively".to_owned(),
    );
    let faults = iron_engine_runtime::observe::faults();
    let panics: Vec<_> = faults.iter().filter(|f| f.kind == "panic").collect();
    assert_eq!(panics.len(), 1, "{faults:?}");
    assert!(panics[0].message.contains("divide by zero"));
    assert!(panics[0].message.contains("faults.rs"));
    assert!(faults.iter().any(|f| f.kind == "js_error"));
    for _ in 0..iron_engine_runtime::observe::FAULT_CAPACITY + 5 {
        iron_engine_runtime::observe::record_fault("js_error", "x".to_owned());
    }
    assert_eq!(
        iron_engine_runtime::observe::faults().len(),
        iron_engine_runtime::observe::FAULT_CAPACITY
    );
}
