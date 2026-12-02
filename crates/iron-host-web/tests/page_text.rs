//! The text bridge in a real page. The app runs on the browser's
//! event loop with one text field; the tests dispatch real DOM events on the
//! hidden `<input>` and read what the field received.
//!
//! One event loop per page, so every test of this file shares one app (see
//! [`page`]). Run with `sh tools/test-wasm.sh --browser iron-host-web`;
//! Node has no DOM and ignores them.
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
    ClipboardEvent, ClipboardEventInit, CompositionEvent, CompositionEventInit, DataTransfer,
    Event, EventTarget, HtmlElement, KeyboardEvent, KeyboardEventInit,
};

/// What the page's text field holds, as its change callback saw it.
type Typed = Rc<RefCell<String>>;

thread_local! {
    static PAGE: RefCell<Option<Typed>> = const { RefCell::new(None) };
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
    // `keyCode` has no init field; the bridge reads it for IME keys (229).
    define(&event, "keyCode", &key_code.into());
    event
}

/// Sets a read-only property of a synthetic event (what the browser would
/// have filled in).
fn define(event: &KeyboardEvent, name: &str, value: &wasm_bindgen::JsValue) {
    let descriptor = js_sys::Object::new();
    js_sys::Reflect::set(&descriptor, &"value".into(), value).expect("descriptor");
    js_sys::Object::define_property(event, &name.into(), &descriptor);
}

fn composition(kind: &str, data: &str) -> CompositionEvent {
    let init = CompositionEventInit::new();
    init.set_data(data);
    init.set_bubbles(true);
    CompositionEvent::new_with_event_init_dict(kind, &init).expect("composition event")
}

/// A `paste` carrying `text`, as the browser fires it after Ctrl/Cmd+V.
fn paste(text: &str) -> ClipboardEvent {
    let data = DataTransfer::new().expect("data transfer");
    data.set_data("text/plain", text).expect("set data");
    let init = ClipboardEventInit::new();
    init.set_clipboard_data(Some(&data));
    init.set_bubbles(true);
    init.set_cancelable(true);
    ClipboardEvent::new_with_event_init_dict("paste", &init).expect("paste event")
}

fn ctrl_key(kind: &str, key: &str, code: &str, key_code: u32) -> KeyboardEvent {
    let event = key_event(kind, key, code, key_code);
    define(&event, "ctrlKey", &true.into());
    event
}

fn fire(target: &EventTarget, event: &Event) {
    target.dispatch_event(event).expect("dispatch");
}

/// The shared page: the app with one focused text field, and the hidden
/// `<input>` that follows it.
async fn page() -> (Typed, HtmlElement) {
    if let Some(typed) = PAGE.with(|slot| slot.borrow().clone()) {
        let input = element("#iron-text-input").expect("hidden input");
        return (typed, input);
    }
    let typed: Typed = Rc::new(RefCell::new(String::new()));
    let seen = typed.clone();
    let field = Md3TextField::new("Name").with_on_change(move |text| {
        *seen.borrow_mut() = text.to_owned();
    });
    let mut app = WinitApp::new("page test", 480, 240);
    app.set_root(field);
    iron_host_web::run(app).expect("the app starts");
    PAGE.with(|slot| *slot.borrow_mut() = Some(typed.clone()));
    assert!(
        until(|| element("canvas").is_some()).await,
        "winit puts its canvas in the page"
    );
    // Tab gives the field the focus; the engine then asks for the hidden
    // input, which takes the DOM focus.
    let canvas = element("canvas").expect("canvas");
    assert!(
        until(|| {
            fire(&canvas, &key_event("keydown", "Tab", "Tab", 9));
            fire(&canvas, &key_event("keyup", "Tab", "Tab", 9));
            element("#iron-text-input").is_some()
        })
        .await,
        "a focused text field creates the hidden input"
    );
    let input = element("#iron-text-input").expect("hidden input");
    (typed, input)
}

/// Empties the field: select all and delete, through the bridge.
async fn clear(typed: &Typed, input: &HtmlElement) {
    for (kind, key, code, vk, ctrl) in [
        ("keydown", "a", "KeyA", 65, true),
        ("keyup", "a", "KeyA", 65, true),
        ("keydown", "Delete", "Delete", 46, false),
        ("keyup", "Delete", "Delete", 46, false),
    ] {
        let event = key_event(kind, key, code, vk);
        if ctrl {
            define(&event, "ctrlKey", &true.into());
        }
        fire(input, &event);
    }
    until(|| typed.borrow().is_empty()).await;
}

/// Smoke test: a key typed into the hidden input reaches the field.
#[dom_test]
async fn a_typed_key_reaches_the_text_field() {
    let (typed, input) = page().await;
    clear(&typed, &input).await;
    fire(&input, &key_event("keydown", "x", "KeyX", 88));
    fire(&input, &key_event("keyup", "x", "KeyX", 88));
    assert!(
        until(|| typed.borrow().as_str() == "x").await,
        "field holds {:?}",
        typed.borrow()
    );
}

/// Smoke test: a finished composition reaches the field as text.
#[dom_test]
async fn a_composition_commits_its_text() {
    let (typed, input) = page().await;
    clear(&typed, &input).await;
    fire(&input, &composition("compositionstart", ""));
    fire(&input, &composition("compositionupdate", "é"));
    fire(&input, &composition("compositionend", "é"));
    assert!(
        until(|| typed.borrow().as_str() == "é").await,
        "field holds {:?}",
        typed.borrow()
    );
}

/// A composition that ends and a key typed right after it, in the
/// same turn of the page, reach the field in that order.
#[dom_test]
async fn a_key_after_a_composition_lands_after_its_text() {
    let (typed, input) = page().await;
    clear(&typed, &input).await;
    fire(&input, &composition("compositionstart", ""));
    fire(&input, &composition("compositionupdate", "é"));
    fire(&input, &composition("compositionend", "é"));
    fire(&input, &key_event("keydown", "a", "KeyA", 65));
    fire(&input, &key_event("keyup", "a", "KeyA", 65));
    until(|| typed.borrow().chars().count() == 2).await;
    assert_eq!(typed.borrow().as_str(), "éa");
}

/// A letter typed while Ctrl+V waits for its `paste` lands after the
/// pasted text, and the V's own `keyup` does not overtake its `keydown`.
#[dom_test]
async fn a_key_typed_while_paste_waits_lands_after_the_pasted_text() {
    let (typed, input) = page().await;
    clear(&typed, &input).await;
    fire(&input, &ctrl_key("keydown", "v", "KeyV", 86));
    fire(&input, &ctrl_key("keyup", "v", "KeyV", 86));
    fire(&input, &key_event("keydown", "b", "KeyB", 66));
    fire(&input, &key_event("keyup", "b", "KeyB", 66));
    fire(&input, &paste("X"));
    until(|| typed.borrow().chars().count() == 2).await;
    sleep(50).await;
    assert_eq!(typed.borrow().as_str(), "Xb");
}

/// Two Ctrl+V before any `paste`: each one pastes its own text.
#[dom_test]
async fn two_pastes_in_a_row_both_land() {
    let (typed, input) = page().await;
    clear(&typed, &input).await;
    fire(&input, &ctrl_key("keydown", "v", "KeyV", 86));
    fire(&input, &ctrl_key("keydown", "v", "KeyV", 86));
    fire(&input, &paste("1"));
    fire(&input, &paste("2"));
    until(|| typed.borrow().chars().count() == 2).await;
    sleep(50).await;
    assert_eq!(typed.borrow().as_str(), "12");
}

/// Replaces `navigator.clipboard` with a recorder of `writeText` (the test
/// page has no permission to write the real one).
fn record_clipboard_writes() -> Rc<RefCell<Vec<String>>> {
    let written: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = written.clone();
    let write = wasm_bindgen::closure::Closure::<dyn FnMut(String) -> js_sys::Promise>::new(
        move |text: String| {
            sink.borrow_mut().push(text);
            js_sys::Promise::resolve(&wasm_bindgen::JsValue::UNDEFINED)
        },
    );
    let fake = js_sys::Object::new();
    js_sys::Reflect::set(&fake, &"writeText".into(), write.as_ref()).expect("writeText");
    write.forget();
    let navigator = web_sys::window().expect("window").navigator();
    let descriptor = js_sys::Object::new();
    js_sys::Reflect::set(&descriptor, &"value".into(), &fake).expect("descriptor");
    js_sys::Reflect::set(&descriptor, &"configurable".into(), &true.into()).expect("descriptor");
    js_sys::Object::define_property(&navigator, &"clipboard".into(), &descriptor);
    written
}

/// Types `text` into the field, one character at a time.
async fn type_text(typed: &Typed, input: &HtmlElement, text: &str) {
    for ch in text.chars() {
        let key = ch.to_string();
        let upper = ch.to_ascii_uppercase();
        let code = format!("Key{upper}");
        fire(input, &key_event("keydown", &key, &code, u32::from(upper)));
        fire(input, &key_event("keyup", &key, &code, u32::from(upper)));
    }
    until(|| typed.borrow().as_str() == text).await;
}

/// Ctrl+V on a non-Latin layout (the V key reads "м" in Russian)
/// waits for its `paste` like the Latin one: the field gets the pasted text
/// once, not the old clipboard and then the new text.
#[dom_test]
async fn paste_on_a_non_latin_layout_pastes_once() {
    let (typed, input) = page().await;
    clear(&typed, &input).await;
    // Something old in the clipboard cache first.
    fire(&input, &ctrl_key("keydown", "v", "KeyV", 86));
    fire(&input, &paste("OLD"));
    until(|| typed.borrow().as_str() == "OLD").await;
    clear(&typed, &input).await;
    fire(&input, &ctrl_key("keydown", "м", "KeyV", 86));
    fire(&input, &ctrl_key("keyup", "м", "KeyV", 86));
    fire(&input, &paste("X"));
    until(|| !typed.borrow().is_empty()).await;
    sleep(200).await;
    assert_eq!(typed.borrow().as_str(), "X");
}

/// "Copy" from the browser's menu (a `copy` event with no Ctrl+C
/// before it) copies the field's selection.
#[dom_test]
async fn copy_from_the_browser_menu_copies_the_selection() {
    let (typed, input) = page().await;
    clear(&typed, &input).await;
    type_text(&typed, &input, "hello").await;
    fire(&input, &ctrl_key("keydown", "a", "KeyA", 65));
    fire(&input, &ctrl_key("keyup", "a", "KeyA", 65));
    sleep(50).await;
    let written = record_clipboard_writes();
    let init = ClipboardEventInit::new();
    init.set_clipboard_data(Some(&DataTransfer::new().expect("data transfer")));
    init.set_bubbles(true);
    init.set_cancelable(true);
    let copy = ClipboardEvent::new_with_event_init_dict("copy", &init).expect("copy event");
    fire(&input, &copy);
    until(|| !written.borrow().is_empty()).await;
    assert_eq!(written.borrow().as_slice(), ["hello".to_owned()]);
}
