//! A page at rest does no work. The app runs in a real page
//! with a few controls and nothing focused; once it has settled, a second
//! of waiting must not draw a frame, lay anything out or tick an animation.
//!
//! One event loop per page, so this file has its own app. Run with
//! `sh tools/test-wasm.sh --browser iron-host-web`.
#![cfg(target_arch = "wasm32")]
// Test code: a failed lookup fails the test, it is not a user-facing crash.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use iron_engine_ui::prelude::*;
use iron_engine_ui::window::WinitApp;
use iron_wasm_test::dom_test;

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

/// The value of `"key":N` in the probe's JSON.
fn counter(json: &str, key: &str) -> u64 {
    let tag = format!("\"{key}\":");
    json.split(&tag)
        .nth(1)
        .and_then(|rest| rest.split([',', '}']).next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(u64::MAX)
}

#[dom_test]
async fn a_settled_page_draws_nothing_for_a_second() {
    let root = FlexContainer::col()
        .with_child(Md3TextField::new("Name"))
        .with_child(Md3Button::new("Save", ButtonVariant::Filled))
        .with_child(Md3Switch::new(false));
    let mut app = WinitApp::new("rest", 480, 320);
    app.set_root(root);
    iron_host_web::run(app).expect("the app starts");
    // Settle: the first frames, the GPU start and any entrance motion.
    let mut drawn = false;
    for _ in 0..150 {
        sleep(20).await;
        if counter(&iron_host_web::iron_probe_json(), "frames") > 0 {
            drawn = true;
            break;
        }
    }
    assert!(
        drawn,
        "the page draws: {}",
        iron_host_web::iron_probe_json()
    );
    sleep(1500).await;
    still_for_a_second("plain page").await;
    // The screen-reader mirror, once on, follows the tree; at rest it must
    // not keep the page busy either.
    iron_host_web::iron_a11y_enable();
    sleep(1500).await;
    let mirror = iron_host_web::iron_a11y_json();
    let elements = counter(&mirror, "elements");
    assert!(
        mirror.contains(r#""active":true"#) && elements > 0 && elements != u64::MAX,
        "the mirror is built: {mirror}"
    );
    still_for_a_second("with the accessibility mirror").await;
    assert_eq!(
        iron_host_web::iron_a11y_json(),
        mirror,
        "the mirror is not rewritten at rest"
    );
}

/// No frame, layout, animation tick or GPU submit for one second.
async fn still_for_a_second(what: &str) {
    let before = iron_host_web::iron_probe_json();
    sleep(1000).await;
    let after = iron_host_web::iron_probe_json();
    for key in ["frames", "layout_calls", "active_ticks", "submits"] {
        assert_eq!(
            counter(&after, key),
            counter(&before, key),
            "{what}: {key} at rest: before {before}, after {after}"
        );
    }
}
