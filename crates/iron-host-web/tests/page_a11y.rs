//! When the accessibility mirror cannot be built, the hidden
//! activation button comes back. The page's `document.createElement` is made
//! to throw for the mirror's root `<div>`; a `Tab` asks for the mirror.
//!
//! One event loop per page, so this file shares one app. Run with
//! `sh tools/test-wasm.sh --browser iron-host-web`; Node has no DOM and
//! ignores the test.
#![cfg(target_arch = "wasm32")]
// Test code: a failed lookup fails the test, it is not a user-facing crash.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use iron_engine_ui::prelude::*;
use iron_engine_ui::window::WinitApp;
use iron_wasm_test::dom_test;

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

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn activation_buttons() -> u32 {
    document()
        .query_selector_all("button[aria-label^=\"Enable accessibility\"]")
        .expect("query")
        .length()
}

/// The mirror fails to build, the button for the next try is back.
#[dom_test]
async fn the_activation_button_comes_back_when_the_mirror_fails() {
    iron_host_web::init();
    let mut app = WinitApp::new("page test", 320, 200);
    app.set_root(Md3Text::new("a11y"));
    iron_host_web::run(app).expect("the app starts");
    assert!(
        until(|| document().query_selector("canvas").ok().flatten().is_some()).await,
        "winit puts its canvas in the page"
    );
    assert_eq!(activation_buttons(), 1, "the button waits for activation");
    // The mirror's root `<div>` cannot be created; count the refusals.
    let patch = js_sys::Function::new_no_args(
        "const real = document.createElement;
         globalThis.__ironDivRefusals = 0;
         document.createElement = function (tag) {
             if (String(tag).toLowerCase() === 'div') {
                 globalThis.__ironDivRefusals += 1;
                 throw new Error('no div');
             }
             return real.apply(this, arguments);
         };
         return real;",
    );
    patch.call0(&wasm_bindgen::JsValue::NULL).expect("patch");
    // A Tab on the page asks for the mirror.
    let init = web_sys::KeyboardEventInit::new();
    init.set_key("Tab");
    init.set_code("Tab");
    init.set_bubbles(true);
    let tab = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init)
        .expect("key event");
    document().dispatch_event(&tab).expect("dispatch");
    let refusals = || {
        js_sys::Reflect::get(&js_sys::global(), &"__ironDivRefusals".into())
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
    };
    let tried = until(|| refusals() > 0.0).await;
    // Put the real `createElement` back before anything else can fail.
    js_sys::Function::new_no_args("delete document.createElement;")
        .call0(&wasm_bindgen::JsValue::NULL)
        .expect("unpatch");
    assert!(tried, "the page tried to build the mirror");
    assert!(
        until(|| activation_buttons() == 1).await,
        "the activation button came back"
    );
}
