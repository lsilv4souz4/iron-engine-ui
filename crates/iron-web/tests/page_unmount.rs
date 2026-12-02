//! After `unmount()` the session refuses writes. A screen is
//! mounted on a real `<canvas>` and unmounted.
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

/// Writes after `unmount()` are errors, not silent successes.
#[dom_test]
async fn a_session_refuses_writes_after_unmount() {
    let on_event = js_sys::Function::new_no_args("");
    let mut session = iron_web::mount_screen(canvas(), SCREEN, on_event).expect("mounts");
    session
        .set_text("nome", "Bia")
        .expect("live session writes");
    session.unmount();
    assert!(session.set_text("nome", "Cris").is_err(), "setText");
    assert!(session.set_bool("nome", true).is_err(), "setBool");
    assert!(session.set_number("nome", 1.0).is_err(), "setNumber");
    assert!(session.navigate("outra").is_err(), "navigate");
    assert!(session.activate("x").is_err(), "activate");
    assert!(session.replace_screen(SCREEN).is_err(), "replaceScreen");
    assert_eq!(session.get_text("nome").unwrap(), "Bia", "reads still work");
}
