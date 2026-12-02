//! A page's `onEvent` that throws is not swallowed. A screen is
//! mounted on a real `<canvas>` with an `onEvent` that throws; a navigation
//! makes the engine call it.
//!
//! One event loop per page, so this file mounts one screen. Run with
//! `sh tools/test-wasm.sh --browser iron-web`; Node has no DOM and ignores
//! the test.
#![cfg(target_arch = "wasm32")]
// Test code: a failed lookup fails the test, it is not a user-facing crash.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use iron_wasm_test::dom_test;
use wasm_bindgen::JsCast;

const SCREEN: &str = r#"{"version":1,"title":"t","state":{"nome":"Ana"},
    "pages":[{"id":"home","root":{"type":"text","text":"Ola, {nome}"}},
             {"id":"outra","root":{"type":"text","text":"x"}}]}"#;

/// Replaces `console.error` by a recorder and returns the list it fills and
/// a function that puts the real one back (a failed assertion prints through
/// it).
fn capture_errors() -> (js_sys::Array, impl FnOnce()) {
    let seen = js_sys::Array::new();
    let console = js_sys::Reflect::get(&js_sys::global(), &"console".into()).expect("console");
    let original = js_sys::Reflect::get(&console, &"error".into()).expect("console.error");
    let record = js_sys::Function::new_with_args(
        "seen",
        "return function () { seen.push(Array.from(arguments).map(String).join(' ')); }",
    )
    .call1(&wasm_bindgen::JsValue::NULL, &seen)
    .expect("recorder");
    js_sys::Reflect::set(&console, &"error".into(), &record).expect("replace error");
    let restore = move || {
        js_sys::Reflect::set(&console, &"error".into(), &original).expect("restore error");
    };
    (seen, restore)
}

fn canvas() -> web_sys::HtmlCanvasElement {
    let document = web_sys::window().unwrap().document().unwrap();
    let canvas: web_sys::HtmlCanvasElement = document
        .create_element("canvas")
        .unwrap()
        .dyn_into()
        .unwrap();
    canvas.set_width(320);
    canvas.set_height(200);
    document.body().unwrap().append_child(&canvas).unwrap();
    canvas
}

/// The exception reaches the console and the fault list; the engine goes
/// on (the navigation itself succeeds).
#[dom_test]
async fn an_on_event_that_throws_is_reported_not_swallowed() {
    let (errors, restore) = capture_errors();
    let on_event = js_sys::Function::new_with_args("event", "throw new Error('boom from onEvent')");
    let session = iron_web::mount_screen(canvas(), SCREEN, on_event).expect("mounts");
    session.navigate("outra").expect("navigation succeeds");
    restore();
    let on_console = errors.iter().any(|m| {
        m.as_string()
            .is_some_and(|m| m.contains("boom from onEvent"))
    });
    assert!(on_console, "console.error got the exception");
    let kept = iron_engine_ui::observe::faults()
        .iter()
        .any(|f| f.kind == "js_error" && f.message.contains("boom from onEvent"));
    assert!(kept, "the exception is kept as a js_error fault");
}
