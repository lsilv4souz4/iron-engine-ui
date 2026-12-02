//! A panic inside `iron_app_run` never crosses the C boundary.
//!
//! This was left open because the run loop opens a window. The boundary is
//! now one function, `run_with`, and `iron_app_run` only hands it the window
//! loop. These tests hand it a loop that does what the window loop does
//! without a window: deliver an event to the C callback through the session
//! (the callback calls back into the ABI, as hosts do), then panic in Rust
//! code, as a widget's handler can. The test process going on is the proof
//! that nothing unwound across `extern "C"` (an unwind out of an
//! `extern "C"` function aborts the process).
#![allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]

use super::*;
use std::ffi::CString;

const SCREEN: &str = r#"{
  "version": 1, "title": "Run",
  "state": {"name": ""},
  "pages": [
    {"id": "home", "root": {"type": "column", "children": [
      {"type": "button", "id": "save", "label": "Save", "on_click": "save"}
    ]}}
  ]
}"#;

/// What the C callback saw.
#[derive(Default)]
struct Seen {
    events: u32,
    /// Status of the re-entrant `iron_app_set_text` made by the callback.
    set_text: IronStatus,
    /// Status of the `iron_app_free` the callback tried (refused while running).
    free: IronStatus,
}

unsafe extern "C" fn on_event(app: *mut IronApp, _event: *const IronEvent, user: *mut c_void) {
    // SAFETY: `user` is the `Seen` of the test, alive for the whole run.
    let seen = unsafe { &mut *user.cast::<Seen>() };
    seen.events += 1;
    let (key, value) = (c"name", c"from the callback");
    // SAFETY: `app` is the live handle the callback was given; the strings
    // are NUL-terminated literals.
    seen.set_text = unsafe { iron_app_set_text(app, key.as_ptr(), value.as_ptr()) };
    // SAFETY: as above; the free is refused (a callback runs, the app runs).
    unsafe { iron_app_free(app) };
    seen.free = iron_last_status();
}

fn last_error_text() -> String {
    let mut buf = vec![0 as c_char; 512];
    // SAFETY: `buf` is writable for its length.
    let _ = unsafe { iron_last_error(buf.as_mut_ptr(), buf.len()) };
    let bytes: Vec<u8> = buf
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// A loaded app with the callback set, and its `Seen`.
fn app_with_callback(seen: &mut Seen) -> *mut IronApp {
    let mut app: *mut IronApp = std::ptr::null_mut();
    let title = CString::new("F12").unwrap();
    // SAFETY: valid string and out pointer.
    let created = unsafe { iron_app_new(title.as_ptr(), 320, 200, &mut app) };
    assert_eq!(created, IRON_OK);
    let screen = CString::new(SCREEN).unwrap();
    // SAFETY: live handle, NUL-terminated text.
    let loaded = unsafe { iron_app_load_json(app, screen.as_ptr()) };
    assert_eq!(loaded, IRON_OK, "{}", last_error_text());
    // SAFETY: live handle; `seen` outlives every call that can deliver.
    let status =
        unsafe { iron_app_set_callback(app, Some(on_event), (seen as *mut Seen).cast::<c_void>()) };
    assert_eq!(status, IRON_OK);
    app
}

/// An event reaches the C callback during the run, then Rust code of
/// the loop panics. The caller gets `IRON_ERR_PANIC` with the panic's own
/// message (it once kept only "internal panic in the run loop"), and the handle
/// is not left running or "inside a callback": it can be read and freed.
#[test]
fn a_panic_inside_the_run_loop_is_reported_and_the_app_can_be_freed() {
    let mut seen = Seen::default();
    let app = app_with_callback(&mut seen);
    // SAFETY: `app` is live.
    let status = unsafe {
        run_with(app, |session, title, _, _| {
            assert_eq!(title, "F12");
            // What the window loop does for a click: the session delivers
            // the event to the C callback.
            session.activate("save").expect("the button exists");
            panic!("a widget handler failed: boom");
        })
    };
    assert_eq!(status, IRON_ERR_PANIC);
    let message = last_error_text();
    assert!(
        message.contains("run loop") && message.contains("boom"),
        "{message}"
    );
    assert_eq!(iron_last_status(), IRON_ERR_PANIC);
    // The callback ran inside the run, called back into the ABI, and could
    // not free the app under its own feet.
    assert_eq!(seen.events, 1);
    assert_eq!(seen.set_text, IRON_OK);
    assert_eq!(seen.free, IRON_ERR_BUSY);
    // SAFETY: `app` is still live: the free inside the callback was refused.
    let (running, depth) = unsafe { ((*app).running.get(), (*app).in_callback.get()) };
    assert!(!running && depth == 0, "running {running}, depth {depth}");
    let mut buf = vec![0 as c_char; 64];
    let key = c"name";
    // SAFETY: live handle, writable buffer.
    let read = unsafe {
        iron_app_get_text(
            app,
            key.as_ptr(),
            buf.as_mut_ptr(),
            buf.len(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(read, IRON_OK);
    // SAFETY: live handle, freed once.
    unsafe { iron_app_free(app) };
    assert_eq!(iron_last_status(), IRON_OK, "{}", last_error_text());
}

/// The same boundary for a loop that fails without panicking: a runtime
/// error, and the app is no longer marked as running.
#[test]
fn a_failing_run_loop_is_a_runtime_error() {
    let mut seen = Seen::default();
    let app = app_with_callback(&mut seen);
    // SAFETY: `app` is live.
    let status = unsafe { run_with(app, |_, _, _, _| fail(IRON_ERR_RUNTIME, "no display")) };
    assert_eq!(status, IRON_ERR_RUNTIME);
    assert_eq!(last_error_text(), "no display");
    // SAFETY: live handle, freed once.
    unsafe { iron_app_free(app) };
    assert_eq!(iron_last_status(), IRON_OK);
}
