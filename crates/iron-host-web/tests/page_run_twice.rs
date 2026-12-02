//! One app per page, and an honest probe. The page starts one app;
//! the tests start a second one (refused), read `iron_probe_json` and count
//! timer wake-ups.
//!
//! One event loop per page, so every test of this file shares one app. Run
//! with `sh tools/test-wasm.sh --browser iron-host-web`; Node has no DOM and
//! ignores them.
#![cfg(target_arch = "wasm32")]
// Test code: a failed lookup fails the test, it is not a user-facing crash.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use iron_engine_ui::core::conductor::MainHandle;
use iron_engine_ui::prelude::*;
use iron_engine_ui::window::WinitApp;
use iron_wasm_test::dom_test;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

thread_local! {
    static PAGE: RefCell<Option<MainHandle>> = const { RefCell::new(None) };
}

/// Waits `ms` milliseconds on the page's clock (lets the event loop run).
async fn sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let window = web_sys::window().expect("window");
        window
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
            .expect("setTimeout");
    });
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .expect("timer");
}

/// Waits until `done` holds, up to two seconds.
async fn until(mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..100 {
        if done() {
            return true;
        }
        sleep(20).await;
    }
    done()
}

/// Starts the page's app (once) and returns its handle.
async fn page() -> MainHandle {
    if let Some(handle) = PAGE.with(|slot| slot.borrow().clone()) {
        return handle;
    }
    // Before the app is built, as the README says: the app reads the clock.
    iron_host_web::init();
    let mut app = WinitApp::new("page test", 320, 200);
    app.set_root(Md3Text::new("one app per page"));
    let handle = app.main_handle();
    iron_host_web::run(app).expect("the app starts");
    PAGE.with(|slot| *slot.borrow_mut() = Some(handle.clone()));
    let document = web_sys::window().unwrap().document().unwrap();
    assert!(
        until(|| document.query_selector("canvas").ok().flatten().is_some()).await,
        "winit puts its canvas in the page"
    );
    handle
}

/// One counter of the probe, `None` when the probe has no such field.
fn probe(field: &str) -> Option<f64> {
    let json = js_sys::JSON::parse(&iron_host_web::iron_probe_json()).expect("probe is JSON");
    js_sys::Reflect::get(&json, &field.into()).ok()?.as_f64()
}

fn activation_buttons() -> u32 {
    web_sys::window()
        .unwrap()
        .document()
        .unwrap()
        .query_selector_all("button[aria-label^=\"Enable accessibility\"]")
        .expect("query")
        .length()
}

/// A second start is refused before it installs anything.
#[dom_test]
async fn a_second_run_is_refused_before_installing_anything() {
    let _ = page().await;
    let buttons = activation_buttons();
    assert_eq!(buttons, 1, "one activation button for the page");
    let second = WinitApp::new("second", 100, 100);
    assert!(
        matches!(
            iron_host_web::try_run(second),
            Err(iron_engine_ui::window::HostError::AlreadyRunning)
        ),
        "refused as an app already running"
    );
    assert_eq!(
        activation_buttons(),
        buttons,
        "the refused start left no second button behind"
    );
}

/// A refused start does not make the probe read a dead app.
#[dom_test]
async fn the_probe_keeps_reading_the_running_app_after_a_refused_run() {
    let _ = page().await;
    assert!(
        until(|| probe("redraw_requests").is_some_and(|n| n > 0.0)).await,
        "the running app asked for a frame"
    );
    let before = probe("redraw_requests").unwrap();
    let _ = iron_host_web::try_run(WinitApp::new("second", 100, 100));
    let after = probe("redraw_requests").expect("still the probe of the first app");
    assert!(after >= before, "counters fell from {before} to {after}");
    assert!(
        iron_host_web::iron_probe_json().contains("\"running\":true"),
        "a running app says so"
    );
}

/// A timer that wakes the app shows in the probe.
#[dom_test]
async fn a_timer_wakeup_is_counted_in_the_probe() {
    let handle = page().await;
    let before = probe("timer_wakeups").expect("the probe counts timer wake-ups");
    let fired = Arc::new(AtomicBool::new(false));
    let flag = fired.clone();
    let _timer = handle
        .run_after(std::time::Duration::from_millis(30), move |_| {
            flag.store(true, Ordering::SeqCst)
        })
        .expect("timer");
    assert!(
        until(|| fired.load(Ordering::SeqCst)).await,
        "the timer ran"
    );
    let after = probe("timer_wakeups").unwrap();
    assert!(after > before, "wake-ups {before} -> {after}");
}
