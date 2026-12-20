//! The page takes a notice over with no Rust: a listener of `iron:notice` that
//! calls `preventDefault()` gets the localized texts and the default banner is
//! not added. Without `preventDefault()` the banner is shown as before.
//! Run with `sh tools/test-wasm.sh --browser iron-host-web`.
#![cfg(target_arch = "wasm32")]
// Test code: a failed lookup fails the test, it is not a user-facing crash.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use iron_host_web::{show_notice, NoticeKind};
use iron_wasm_test::dom_test;
use wasm_bindgen::JsValue;

fn script(code: &str) -> String {
    js_sys::Function::new_no_args(code)
        .call0(&JsValue::NULL)
        .expect("the script runs")
        .as_string()
        .unwrap_or_default()
}

fn banner_exists() -> bool {
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.query_selector("#iron-notice").ok().flatten())
        .is_some()
}

#[dom_test]
async fn a_page_listener_can_take_the_notice_over() {
    script(
        "window.__seen = []; window.__take = true;
         window.addEventListener('iron:notice', (event) => {
           window.__seen.push(event.detail);
           if (window.__take) event.preventDefault();
         });",
    );
    show_notice(NoticeKind::NoWebGpu, "no adapter");
    let seen = script("return JSON.stringify(window.__seen);");
    assert!(seen.contains(r#""kind":"no-webgpu""#), "{seen}");
    assert!(seen.contains(r#""detail":"no adapter""#), "{seen}");
    assert!(!seen.contains(r#""message":"""#), "localized text: {seen}");
    assert!(
        !seen.contains(r#""reloadLabel":"""#),
        "localized label: {seen}"
    );
    assert!(!banner_exists(), "the page took the notice over");

    script("window.__take = false;");
    show_notice(NoticeKind::GpuFailed, "gpu");
    assert!(
        banner_exists(),
        "a listener that only watches changes nothing"
    );
}
