//! A browser whose WebGPU gives no adapter.
//! `navigator.gpu` exists but `requestAdapter()` answers `null`, so the host's
//! GPU recovery runs out of attempts. The library tells the page: an app that
//! set its own notice handler gets the notice instead of the default banner.
//!
//! One event loop per page: this file runs one app.
//! Run with `sh tools/test-wasm.sh --browser iron-host-web`.
#![cfg(target_arch = "wasm32")]
// Test code: a failed lookup fails the test, it is not a user-facing crash.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use iron_engine_ui::prelude::*;
use iron_engine_ui::window::WinitApp;
use iron_wasm_test::dom_test;
use std::cell::RefCell;
use std::rc::Rc;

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

fn banner_exists() -> bool {
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.query_selector("#iron-notice").ok().flatten())
        .is_some()
}

/// `navigator.gpu.requestAdapter()` answers `null`: no adapter.
fn refuse_adapters() {
    let window = web_sys::window().expect("window");
    let navigator = js_sys::Reflect::get(&window, &"navigator".into()).expect("navigator");
    let gpu = js_sys::Reflect::get(&navigator, &"gpu".into()).expect("gpu");
    assert!(!gpu.is_undefined(), "this test needs a browser with WebGPU");
    let refuse = js_sys::Function::new_no_args("return Promise.resolve(null);");
    js_sys::Reflect::set(&gpu, &"requestAdapter".into(), &refuse).expect("override");
}

#[dom_test]
async fn a_gpu_that_cannot_start_hands_the_notice_to_the_app() {
    // The page clock first: `Instant::now()` before `init()` leaves it frozen.
    iron_host_web::init();
    refuse_adapters();
    let seen: Rc<RefCell<Vec<iron_host_web::NoticeKind>>> = Rc::default();
    let sink = seen.clone();
    iron_host_web::set_notice_handler(move |notice| sink.borrow_mut().push(notice.kind));
    let mut app = WinitApp::new("no adapter", 480, 240);
    app.set_root(Md3TextField::new("Name"));
    iron_host_web::run(app).expect("the app starts");
    assert!(
        until(|| !seen.borrow().is_empty(), 15000).await,
        "the host tells the page when the GPU cannot be recovered"
    );
    assert_eq!(
        seen.borrow().as_slice(),
        [iron_host_web::NoticeKind::GpuFailed],
        "told once, as a GPU failure (WebGPU exists)"
    );
    assert!(
        !banner_exists(),
        "the app's handler replaces the default banner"
    );
}
