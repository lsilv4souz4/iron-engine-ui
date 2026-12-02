//! A canvas larger than the device's biggest 2D texture.
//! 4200 CSS px at a device pixel ratio of 2 are 8400 px, over the 8192 that
//! WebGPU guarantees. The headless page cannot change its ratio, so the test
//! asks for the same 8400 px at ratio 1. The surface must be limited to the
//! device's limit: no validation error, so no GPU failure and no notice.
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

fn canvas() -> Option<web_sys::HtmlCanvasElement> {
    web_sys::window()?
        .document()?
        .query_selector("canvas")
        .ok()??
        .dyn_into::<web_sys::HtmlCanvasElement>()
        .ok()
}

fn banner_exists() -> bool {
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.query_selector("#iron-notice").ok().flatten())
        .is_some()
}

#[dom_test]
async fn a_canvas_over_the_texture_limit_keeps_the_gpu_alive() {
    iron_host_web::init();
    // Whatever the page would show, the app's handler records it.
    let told: Rc<RefCell<Vec<iron_host_web::NoticeKind>>> = Rc::default();
    let sink = told.clone();
    iron_host_web::set_notice_handler(move |notice| sink.borrow_mut().push(notice.kind));
    let mut app = WinitApp::new("big canvas", 480, 240);
    app.set_root(Md3TextField::new("Name"));
    iron_host_web::run(app).expect("the app starts");
    for _ in 0..100 {
        if canvas().is_some() {
            break;
        }
        sleep(20).await;
    }
    let canvas = canvas().expect("winit puts its canvas in the page");
    // The GPU is up and drawing at the normal size.
    sleep(1500).await;
    assert!(told.borrow().is_empty(), "no failure at the normal size");

    // 8400 px wide: more than the default `maxTextureDimension2D` of 8192.
    canvas
        .set_attribute("style", "width:8400px;height:240px")
        .expect("style");
    sleep(3000).await;
    assert!(
        told.borrow().is_empty() && !banner_exists(),
        "an oversized canvas must not fail the GPU: {:?}",
        told.borrow()
    );
    assert!(
        canvas.width() <= 8192,
        "the surface is limited to the device: {} px",
        canvas.width()
    );
}
