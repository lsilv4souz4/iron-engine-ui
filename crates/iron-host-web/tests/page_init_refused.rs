//! Time read before `init()` must not freeze the page
//! clock (it once did: the zero placeholder was kept as the clock for good,
//! and a UI timer never came due, waking the page every 30 ms).
//!
//! This file runs no app and has one test: the installers are process-wide,
//! so a second file would see them already taken. Run with
//! `sh tools/test-wasm.sh --browser iron-host-web`.
#![cfg(target_arch = "wasm32")]
// Test code: a failed lookup fails the test, it is not a user-facing crash.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use iron_wasm_test::dom_test;

/// Replaces `console.warn` by a recorder and returns the list it fills and a
/// function that puts the real one back.
fn capture_warnings() -> (js_sys::Array, impl FnOnce()) {
    let seen = js_sys::Array::new();
    let console = js_sys::Reflect::get(&js_sys::global(), &"console".into()).expect("console");
    let original = js_sys::Reflect::get(&console, &"warn".into()).expect("console.warn");
    let record = js_sys::Function::new_with_args(
        "seen",
        "return function () { seen.push(Array.from(arguments).map(String).join(' ')); }",
    )
    .call1(&wasm_bindgen::JsValue::NULL, &seen)
    .expect("recorder");
    js_sys::Reflect::set(&console, &"warn".into(), &record).expect("replace warn");
    let restore = move || {
        js_sys::Reflect::set(&console, &"warn".into(), &original).expect("restore warn");
    };
    (seen, restore)
}

/// Time read before `init()` (an app built first, a static) does not
/// leave the page clock stuck at zero: after `init()` time moves, and the
/// page clock is not reported as refused.
#[dom_test]
async fn the_clock_runs_even_when_read_before_init() {
    let early = iron_engine_ui::time::Instant::now();
    let (warnings, restore) = capture_warnings();
    iron_host_web::init();
    restore();
    let refused = warnings
        .iter()
        .any(|m| m.as_string().is_some_and(|m| m.contains("the page clock")));
    assert!(!refused, "the page clock is installed, not refused");
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let window = web_sys::window().expect("window");
        window
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 30)
            .expect("setTimeout");
    });
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .expect("timer");
    let later = iron_engine_ui::time::Instant::now();
    assert!(
        later.duration_since(early) >= std::time::Duration::from_millis(20),
        "time moves after init: {:?}",
        later.duration_since(early)
    );
}
