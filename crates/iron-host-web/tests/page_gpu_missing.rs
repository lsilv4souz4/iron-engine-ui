//! A browser without WebGPU. The library itself says so
//! on the page; the app is not left with a blank canvas and an empty console.
//!
//! The test removes `navigator.gpu` before the app starts, as a browser
//! without WebGPU would be. One event loop per page: this file runs one app.
//! Run with `sh tools/test-wasm.sh --browser iron-host-web`.
#![cfg(target_arch = "wasm32")]
// Test code: a failed lookup fails the test, it is not a user-facing crash.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use iron_engine_ui::prelude::*;
use iron_engine_ui::window::WinitApp;
use iron_wasm_test::dom_test;
use wasm_bindgen::JsCast;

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

async fn until(mut done: impl FnMut() -> bool, ms: i32) -> bool {
    for _ in 0..(ms / 20) {
        if done() {
            return true;
        }
        sleep(20).await;
    }
    done()
}

fn notice() -> Option<web_sys::HtmlElement> {
    web_sys::window()?
        .document()?
        .query_selector("#iron-notice")
        .ok()??
        .dyn_into::<web_sys::HtmlElement>()
        .ok()
}

/// Hides `navigator.gpu`, the way a browser without WebGPU lacks it.
fn remove_webgpu() {
    let window = web_sys::window().expect("window");
    let navigator = js_sys::Reflect::get(&window, &"navigator".into()).expect("navigator");
    let proto = js_sys::Reflect::get_prototype_of(&navigator).expect("prototype");
    js_sys::Reflect::delete_property(proto.unchecked_ref::<js_sys::Object>(), &"gpu".into())
        .expect("delete gpu");
    assert!(
        js_sys::Reflect::get(&navigator, &"gpu".into())
            .expect("read gpu")
            .is_undefined(),
        "navigator.gpu is gone"
    );
}

/// Without WebGPU the page shows the library's notice, with a way to reload,
/// and the console gets the same text.
#[dom_test]
async fn a_browser_without_webgpu_gets_a_notice_on_the_page() {
    iron_host_web::init();
    remove_webgpu();
    let mut app = WinitApp::new("no webgpu", 480, 240);
    app.set_root(Md3TextField::new("Name"));
    // Whether `run` fails at once or the app fails later, the page is told.
    let _ = iron_host_web::run(app);
    assert!(
        until(|| notice().is_some(), 8000).await,
        "the library puts a notice on the page when WebGPU is missing"
    );
    let banner = notice().expect("notice");
    let text = banner.text_content().unwrap_or_default();
    assert!(
        text.contains("WebGPU"),
        "the notice names the missing feature: {text:?}"
    );
    assert!(
        banner.query_selector("button").unwrap().is_some(),
        "the notice offers to reload"
    );
}
