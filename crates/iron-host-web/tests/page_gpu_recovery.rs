//! The host recovers from a lost GPU device in a real page.
//!
//! Chrome gives a page no way to lose a device on purpose: `device.destroy()`
//! reports the reason "destroyed", which the host treats as its own disposal,
//! not a failure. What the browser reports for a real loss (a GPU process
//! crash, a driver reset) is `GPUDeviceLostInfo` with the reason "unknown".
//! So the test wraps `GPUAdapter.requestDevice`: it keeps each device it hands
//! out and gives it a `lost` promise the test controls, then settles the first
//! one with reason "unknown". Everything after that is the host's own code: it
//! must start a new GPU generation (a second device) and draw on it.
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
use wasm_bindgen::JsValue;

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

/// Wraps `requestDevice`: every device is kept in `window.__ironDevices`,
/// counts its `queue.submit` calls in `__submits`, and has a `lost` promise
/// settled by its `__lose(reason)`.
fn watch_devices() {
    let install = js_sys::Function::new_no_args(
        "window.__ironDevices = [];
         const original = GPUAdapter.prototype.requestDevice;
         GPUAdapter.prototype.requestDevice = async function (...args) {
           const device = await original.apply(this, args);
           let settle;
           const lost = new Promise((resolve) => { settle = resolve; });
           Object.defineProperty(device, 'lost', { get: () => lost });
           device.__lose = (reason) => settle({ reason, message: 'test loss' });
           device.__submits = 0;
           const submit = device.queue.submit.bind(device.queue);
           device.queue.submit = (buffers) => { device.__submits += 1; return submit(buffers); };
           window.__ironDevices.push(device);
           return device;
         };",
    );
    install.call0(&JsValue::NULL).expect("install the wrapper");
}

fn devices() -> js_sys::Array {
    let window = web_sys::window().expect("window");
    js_sys::Reflect::get(&window, &"__ironDevices".into())
        .expect("devices")
        .into()
}

fn submits_of(device: &JsValue) -> f64 {
    js_sys::Reflect::get(device, &"__submits".into())
        .ok()
        .and_then(|n| n.as_f64())
        .unwrap_or(0.0)
}

#[dom_test]
async fn a_lost_device_gives_a_new_generation_that_draws() {
    // The page clock first: `Instant::now()` before `init()` leaves it frozen.
    iron_host_web::init();
    watch_devices();
    // A notice means the host gave up; the test wants it to recover instead.
    let told: Rc<RefCell<Vec<iron_host_web::NoticeKind>>> = Rc::default();
    let sink = told.clone();
    iron_host_web::set_notice_handler(move |notice| sink.borrow_mut().push(notice.kind));
    let mut app = WinitApp::new("device loss", 480, 240);
    app.set_root(Md3TextField::new("Name"));
    iron_host_web::run(app).expect("the app starts");

    assert!(
        until(
            || devices().length() >= 1 && submits_of(&devices().get(0)) > 0.0,
            10000
        )
        .await,
        "the first generation draws"
    );
    let first = devices().get(0);
    let before = devices().length();

    let lose = js_sys::Reflect::get(&first, &"__lose".into()).expect("__lose");
    let lose: js_sys::Function = lose.into();
    lose.call1(&first, &"unknown".into()).expect("lose");

    assert!(
        until(|| devices().length() > before, 10000).await,
        "a lost device starts a new GPU generation (a second device); notices: {:?}",
        told.borrow()
    );
    let second = devices().get(devices().length() - 1);
    assert!(
        until(|| submits_of(&second) > 0.0, 10000).await,
        "the new generation draws; notices: {:?}",
        told.borrow()
    );
    assert!(told.borrow().is_empty(), "no failure notice: recovered");
}
