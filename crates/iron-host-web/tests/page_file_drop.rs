//! Files dropped on the page. The app has an `on_file_drop`
//! handler; the tests dispatch real `drop` events (a `DataTransfer` with
//! `File`s) on the document and read the batch the handler got.
//!
//! One event loop per page, so every test of this file shares one app. Run
//! with `sh tools/test-wasm.sh --browser iron-host-web`; Node has no DOM and
//! ignores them.
#![cfg(target_arch = "wasm32")]
// Test code: a failed lookup fails the test, it is not a user-facing crash.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use iron_engine_ui::core::file_drop::FileDropBatch;
use iron_engine_ui::prelude::*;
use iron_engine_ui::window::WinitApp;
use iron_wasm_test::dom_test;
use std::cell::RefCell;
use std::rc::Rc;

type Batches = Rc<RefCell<Vec<FileDropBatch>>>;

thread_local! {
    static PAGE: RefCell<Option<Batches>> = const { RefCell::new(None) };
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

/// The shared page: the app with a drop handler that keeps every batch.
async fn page() -> Batches {
    if let Some(batches) = PAGE.with(|slot| slot.borrow().clone()) {
        return batches;
    }
    let batches: Batches = Rc::new(RefCell::new(Vec::new()));
    let sink = batches.clone();
    let mut app = WinitApp::new("page test", 320, 200)
        .with_on_file_drop(move |_app, batch| sink.borrow_mut().push(batch));
    app.set_root(Md3Text::new("Drop files here"));
    iron_host_web::run(app).expect("the app starts");
    PAGE.with(|slot| *slot.borrow_mut() = Some(batches.clone()));
    let document = web_sys::window().unwrap().document().unwrap();
    assert!(
        until(|| document.query_selector("canvas").ok().flatten().is_some()).await,
        "winit puts its canvas in the page"
    );
    batches
}

fn file(name: &str, bytes: &[u8]) -> web_sys::File {
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    web_sys::File::new_with_u8_array_sequence(&parts, name).expect("file")
}

/// Dispatches a `drop` with `files` on the document, as the browser does.
fn drop_files(files: &[web_sys::File]) {
    let data = web_sys::DataTransfer::new().expect("data transfer");
    for file in files {
        data.items().add_with_file(file).expect("add file");
    }
    let init = web_sys::DragEventInit::new();
    init.set_data_transfer(Some(&data));
    init.set_bubbles(true);
    init.set_cancelable(true);
    let event = web_sys::DragEvent::new_with_event_init_dict("drop", &init).expect("drag event");
    web_sys::window()
        .unwrap()
        .document()
        .unwrap()
        .dispatch_event(&event)
        .expect("dispatch");
}

/// Replaces `console.warn` by a recorder and returns the list it fills.
fn capture_warnings() -> js_sys::Array {
    let seen = js_sys::Array::new();
    let console = js_sys::Reflect::get(&js_sys::global(), &"console".into()).expect("console");
    let record =
        js_sys::Function::new_with_args("seen", "return function (m) { seen.push(String(m)); }")
            .call1(&wasm_bindgen::JsValue::NULL, &seen)
            .expect("recorder");
    js_sys::Reflect::set(&console, &"warn".into(), &record).expect("replace warn");
    seen
}

/// A file the browser cannot read: `arrayBuffer()` rejects, as it does for a
/// folder or a file that went away.
fn unreadable(name: &str) -> web_sys::File {
    let file = file(name, b"x");
    let reject =
        js_sys::Function::new_no_args("return Promise.reject(new Error('NotReadableError'));");
    js_sys::Reflect::set(&file, &"arrayBuffer".into(), &reject).expect("override");
    file
}

/// Guard: a readable file arrives with all its bytes, once.
#[dom_test]
async fn a_dropped_file_arrives_with_its_bytes() {
    let batches = page().await;
    let before = batches.borrow().len();
    drop_files(&[file("a.bin", &[1, 2, 3, 4, 5])]);
    assert!(until(|| batches.borrow().len() > before).await, "a batch");
    let batches = batches.borrow();
    let dropped = &batches[before].files[0];
    assert_eq!(dropped.name, "a.bin");
    assert_eq!(dropped.bytes.as_deref(), Some(&[1_u8, 2, 3, 4, 5][..]));
}

/// A file whose read fails is warned about and not delivered as empty.
#[dom_test]
async fn an_unreadable_file_is_warned_and_not_delivered() {
    let batches = page().await;
    let before = batches.borrow().len();
    let warnings = capture_warnings();
    drop_files(&[unreadable("bad.txt"), file("good.txt", b"ok")]);
    assert!(
        until(|| batches.borrow().len() > before).await,
        "the readable file still arrives"
    );
    let batches = batches.borrow();
    let names: Vec<&str> = batches[before]
        .files
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, ["good.txt"], "the unreadable file is not delivered");
    let warned = warnings
        .iter()
        .any(|m| m.as_string().is_some_and(|m| m.contains("bad.txt")));
    assert!(warned, "the read failure reaches the console");
}
