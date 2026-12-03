//! `TelemetryRecorder` feeds the shared `iron-observe` component. Own file:
//! the observer is process-wide.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::telemetry::{Area, Severity, TelemetryRecorder};

#[test]
fn a_recorded_issue_reaches_the_shared_observer() {
    let observer = iron_engine_runtime::observe::global();
    observer.reset();
    observer.set_enabled(true);
    let recorder = TelemetryRecorder::new("observe-test", "0.0.0");
    recorder.record_issue(Severity::Warn, Area::Stability, "forward_probe", "probe");
    let issues = observer.snapshot().issues;
    observer.set_enabled(false);
    observer.reset();
    assert!(
        issues.iter().any(|i| i.code == "forward_probe"),
        "issue missing: {issues:?}"
    );
}
