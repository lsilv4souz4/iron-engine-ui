//! Two text fields in a real page, for what happens when the
//! focus moves from one to the other in the middle of a composition.
//!
//! One event loop per page, so this file has its own app (see
//! `page_text.rs` for the single-field page). Run with
//! `sh tools/test-wasm.sh --browser iron-host-web`.
#![cfg(target_arch = "wasm32")]
// Test code: a failed lookup fails the test, it is not a user-facing crash.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use iron_engine_ui::prelude::*;
use iron_engine_ui::window::WinitApp;
use iron_wasm_test::dom_test;
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use web_sys::{
    CompositionEvent, CompositionEventInit, Event, EventTarget, HtmlElement, KeyboardEvent,
    KeyboardEventInit,
};

type Typed = Rc<RefCell<String>>;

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

async fn until(mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..100 {
        if done() {
            return true;
        }
        sleep(20).await;
    }
    done()
}

fn element(selector: &str) -> Option<HtmlElement> {
    web_sys::window()?
        .document()?
        .query_selector(selector)
        .ok()??
        .dyn_into::<HtmlElement>()
        .ok()
}

fn key_event(kind: &str, key: &str, code: &str, key_code: u32) -> KeyboardEvent {
    let init = KeyboardEventInit::new();
    init.set_key(key);
    init.set_code(code);
    init.set_bubbles(true);
    init.set_cancelable(true);
    let event = KeyboardEvent::new_with_keyboard_event_init_dict(kind, &init).expect("key event");
    let descriptor = js_sys::Object::new();
    js_sys::Reflect::set(&descriptor, &"value".into(), &key_code.into()).expect("descriptor");
    js_sys::Object::define_property(&event, &"keyCode".into(), &descriptor);
    event
}

fn composition(kind: &str, data: &str) -> CompositionEvent {
    let init = CompositionEventInit::new();
    init.set_data(data);
    init.set_bubbles(true);
    CompositionEvent::new_with_event_init_dict(kind, &init).expect("composition event")
}

fn fire(target: &EventTarget, event: &Event) {
    target.dispatch_event(event).expect("dispatch");
}

/// Composing "ni" in the first field, then Tab to the second one; the
/// browser ends the abandoned composition afterwards (as it does when the
/// focus moves). Nothing of it may land in the second field.
#[dom_test]
async fn a_composition_left_behind_does_not_land_in_the_next_field() {
    let first: Typed = Rc::new(RefCell::new(String::new()));
    let second: Typed = Rc::new(RefCell::new(String::new()));
    let (a, b) = (first.clone(), second.clone());
    let root = FlexContainer::col()
        .with_child(
            Md3TextField::new("First").with_on_change(move |t| *a.borrow_mut() = t.to_owned()),
        )
        .with_child(
            Md3TextField::new("Second").with_on_change(move |t| *b.borrow_mut() = t.to_owned()),
        );
    let mut app = WinitApp::new("two fields", 480, 320);
    app.set_root(root);
    iron_host_web::run(app).expect("the app starts");
    assert!(until(|| element("canvas").is_some()).await, "canvas");
    let canvas = element("canvas").expect("canvas");
    // The app has drawn (its tree is laid out) before the one Tab.
    assert!(
        until(|| !iron_host_web::iron_probe_json().contains(r#""frames":0,"#)).await,
        "the app draws a frame: {}",
        iron_host_web::iron_probe_json()
    );
    // One Tab: the first field takes the focus (several would walk past it).
    fire(&canvas, &key_event("keydown", "Tab", "Tab", 9));
    fire(&canvas, &key_event("keyup", "Tab", "Tab", 9));
    assert!(
        until(|| element("#iron-text-input").is_some()).await,
        "the first field takes the focus"
    );
    let input = element("#iron-text-input").expect("hidden input");
    // Proof of where the focus is: a letter lands in the first field.
    fire(&input, &key_event("keydown", "z", "KeyZ", 90));
    fire(&input, &key_event("keyup", "z", "KeyZ", 90));
    assert!(
        until(|| first.borrow().as_str() == "z").await,
        "first holds {:?}, second {:?}",
        first.borrow(),
        second.borrow()
    );
    fire(&input, &key_event("keydown", "Backspace", "Backspace", 8));
    fire(&input, &key_event("keyup", "Backspace", "Backspace", 8));
    assert!(until(|| first.borrow().is_empty()).await, "first emptied");
    fire(&input, &composition("compositionstart", ""));
    fire(&input, &composition("compositionupdate", "ni"));
    sleep(50).await;
    // Tab while composing moves the engine's focus to the second field.
    fire(&input, &key_event("keydown", "Tab", "Tab", 9));
    fire(&input, &key_event("keyup", "Tab", "Tab", 9));
    sleep(100).await;
    fire(&input, &composition("compositionend", "ni"));
    sleep(200).await;
    // Like the desktop, the composition may stay in the field it was typed
    // in ("ni" or nothing there); it must never move to the next one.
    assert!(
        matches!(first.borrow().as_str(), "" | "ni"),
        "first holds {:?}",
        first.borrow()
    );
    assert_eq!(
        second.borrow().as_str(),
        "",
        "nothing lands in the next field"
    );
    // The second field still takes a new composition.
    fire(&input, &composition("compositionstart", ""));
    fire(&input, &composition("compositionupdate", "é"));
    fire(&input, &composition("compositionend", "é"));
    assert!(
        until(|| second.borrow().as_str() == "é").await,
        "second holds {:?}, first {:?}, {}",
        second.borrow(),
        first.borrow(),
        iron_host_web::iron_probe_json()
    );
}
