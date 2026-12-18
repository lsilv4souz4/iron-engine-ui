#![allow(unsafe_code)]
//! Integration tests of the C ABI, called through `iron_ffi::abi` exactly as
//! a C host would call it. `iron_app_run` is never called (it opens a window).
// The C ABI is native only (`iron_ffi::abi` does not exist on wasm32).
#![cfg(not(target_arch = "wasm32"))]
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use iron_ffi::abi::*;
use std::ffi::{c_char, c_void, CString};
use std::ptr;

const SCREEN: &str = r#"{
  "version": 1, "title": "Test",
  "state": {"name": "", "agree": false, "volume": 40},
  "pages": [
    {"id": "home", "root": {"type": "column", "children": [
      {"type": "text", "text": "Hello"},
      {"type": "switch", "label": "Agree", "bind": "agree"},
      {"type": "button", "id": "save", "label": "Save", "on_click": "save"},
      {"type": "button", "id": "reenter", "label": "Re", "on_click": "reenter"},
      {"type": "button", "id": "free", "label": "Free", "on_click": "free"},
      {"type": "button", "id": "go", "label": "Go", "on_click": "navigate:settings"}
    ]}},
    {"id": "settings", "root": {"type": "text", "text": "Settings"}}
  ]
}"#;

fn cstr(s: &str) -> CString {
    CString::new(s).unwrap_or_default()
}

/// Reads a buffer up to its first NUL (no `CStr` needed, so no unsafe).
fn read_c(buf: &[c_char]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let bytes: Vec<u8> = buf[..end].iter().map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Frees the app when dropped (the test's own handle).
struct Handle(*mut IronApp);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the pointer came from `iron_app_new` and is freed only here.
        unsafe { iron_app_free(self.0) };
    }
}

fn new_app(title: &str) -> Handle {
    let mut p: *mut IronApp = ptr::null_mut();
    let t = cstr(title);
    // SAFETY: `t` is NUL-terminated and alive; `p` is a valid out pointer.
    let st = unsafe { iron_app_new(t.as_ptr(), 320, 240, &mut p) };
    assert_eq!(st, IRON_OK, "{}", last_error());
    assert!(!p.is_null());
    Handle(p)
}

fn last_error() -> String {
    let mut buf: Vec<c_char> = vec![0; 512];
    // SAFETY: `buf` is writable for `buf.len()` bytes.
    let _ = unsafe { iron_last_error(buf.as_mut_ptr(), buf.len()) };
    read_c(&buf)
}

fn load_json(p: *mut IronApp, json: &str) -> IronStatus {
    let j = cstr(json);
    // SAFETY: `p` is a live handle of this test; `j` is NUL-terminated.
    unsafe { iron_app_load_json(p, j.as_ptr()) }
}

fn set_text(p: *mut IronApp, key: &str, value: &str) -> IronStatus {
    let (k, v) = (cstr(key), cstr(value));
    // SAFETY: `p` is a live handle; `k` and `v` are NUL-terminated and alive.
    unsafe { iron_app_set_text(p, k.as_ptr(), v.as_ptr()) }
}

fn set_bool(p: *mut IronApp, key: &str, value: i32) -> IronStatus {
    let k = cstr(key);
    // SAFETY: `p` is a live handle; `k` is NUL-terminated and alive.
    unsafe { iron_app_set_bool(p, k.as_ptr(), value) }
}

fn set_number(p: *mut IronApp, key: &str, value: f64) -> IronStatus {
    let k = cstr(key);
    // SAFETY: `p` is a live handle; `k` is NUL-terminated and alive.
    unsafe { iron_app_set_number(p, k.as_ptr(), value) }
}

fn get_text(p: *mut IronApp, key: &str) -> Result<String, IronStatus> {
    let mut buf: Vec<c_char> = vec![0; 256];
    let mut len = 0usize;
    let k = cstr(key);
    // SAFETY: `p` is a live handle; `k` is NUL-terminated; `buf` is writable
    // for its full length; `len` is a valid out pointer.
    let st = unsafe { iron_app_get_text(p, k.as_ptr(), buf.as_mut_ptr(), buf.len(), &mut len) };
    if st != IRON_OK {
        return Err(st);
    }
    Ok(read_c(&buf))
}

fn get_bool(p: *mut IronApp, key: &str) -> Result<i32, IronStatus> {
    let mut out: i32 = -1;
    let k = cstr(key);
    // SAFETY: `p` is a live handle; `k` is NUL-terminated; `out` is writable.
    let st = unsafe { iron_app_get_bool(p, k.as_ptr(), &mut out) };
    if st == IRON_OK {
        Ok(out)
    } else {
        Err(st)
    }
}

fn get_number(p: *mut IronApp, key: &str) -> Result<f64, IronStatus> {
    let mut out: f64 = f64::NAN;
    let k = cstr(key);
    // SAFETY: `p` is a live handle; `k` is NUL-terminated; `out` is writable.
    let st = unsafe { iron_app_get_number(p, k.as_ptr(), &mut out) };
    if st == IRON_OK {
        Ok(out)
    } else {
        Err(st)
    }
}

fn activate(p: *mut IronApp, id: &str) -> IronStatus {
    let k = cstr(id);
    // SAFETY: `p` is a live handle; `k` is NUL-terminated and alive.
    unsafe { iron_app_activate(p, k.as_ptr()) }
}

fn navigate(p: *mut IronApp, id: &str) -> IronStatus {
    let k = cstr(id);
    // SAFETY: `p` is a live handle; `k` is NUL-terminated and alive.
    unsafe { iron_app_navigate(p, k.as_ptr()) }
}

fn current_page(p: *mut IronApp) -> Result<String, IronStatus> {
    let mut buf: Vec<c_char> = vec![0; 256];
    let mut len = 0usize;
    // SAFETY: `p` is a live handle; `buf` is writable for its length; `len` is
    // a valid out pointer.
    let st = unsafe { iron_app_current_page(p, buf.as_mut_ptr(), buf.len(), &mut len) };
    if st == IRON_OK {
        Ok(read_c(&buf))
    } else {
        Err(st)
    }
}

/// A probe the callback writes into: the events it saw and what its own
/// re-entrant calls returned.
#[derive(Default)]
struct Probe {
    events: Vec<(u32, String, String, String)>,
    user_data: usize,
    reentrant_status: Option<IronStatus>,
    free_called: bool,
}

/// # Safety
/// `p` must be NUL-terminated and valid for the duration of the call.
unsafe fn string_at(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: non-null and NUL-terminated per the caller's contract.
    let s = unsafe { std::ffi::CStr::from_ptr(p) };
    s.to_string_lossy().into_owned()
}

/// Records every event; for the actions `reenter` and `free` it calls back
/// into the library on the same app.
unsafe extern "C" fn probe_cb(app: *mut IronApp, ev: *const IronEvent, user_data: *mut c_void) {
    // SAFETY: `user_data` is the `Probe` the test passed, alive and not
    // otherwise borrowed while the call runs.
    let probe = unsafe { &mut *user_data.cast::<Probe>() };
    probe.user_data = user_data as usize;
    // SAFETY: the library passes a valid event for the duration of the call.
    let event = unsafe { &*ev };
    // SAFETY: the strings of an event are valid during the callback.
    let (source, action, value) = unsafe {
        (
            string_at(event.source),
            string_at(event.action),
            string_at(event.value),
        )
    };
    probe
        .events
        .push((event.kind, source, action.clone(), value));
    match action.as_str() {
        "reenter" => {
            let k = cstr("name");
            let v = cstr("from callback");
            // SAFETY: `app` is the live handle running this callback.
            let st = unsafe { iron_app_set_text(app, k.as_ptr(), v.as_ptr()) };
            probe.reentrant_status = Some(st);
        }
        "free" => {
            // SAFETY: `app` is live; the library must refuse the free here.
            unsafe { iron_app_free(app) };
            probe.free_called = true;
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------

#[test]
fn versions_are_reported() {
    assert_eq!(iron_abi_version(), 1);
    // SAFETY: `iron_version` returns a static NUL-terminated string.
    let v = unsafe { string_at(iron_version()) };
    assert!(!v.is_empty());
    assert!(v.starts_with(env!("CARGO_PKG_VERSION")), "{v}");
}

#[test]
fn new_with_null_title_fails_with_message() {
    let mut p: *mut IronApp = ptr::null_mut();
    // SAFETY: a NULL title is part of the contract under test; `p` is writable.
    let st = unsafe { iron_app_new(ptr::null(), 320, 240, &mut p) };
    assert_eq!(st, IRON_ERR_NULL);
    assert!(p.is_null());
    assert!(!last_error().is_empty());
}

#[test]
fn success_clears_the_last_error() {
    let mut p: *mut IronApp = ptr::null_mut();
    // SAFETY: `p` is writable; a NULL title is the failure under test.
    let _ = unsafe { iron_app_new(ptr::null(), 1, 1, &mut p) };
    assert!(!last_error().is_empty());
    let h = new_app("Ok");
    assert!(!h.0.is_null());
    assert_eq!(last_error(), "");
}

#[test]
fn new_rejects_bad_size() {
    let mut p: *mut IronApp = ptr::null_mut();
    let t = cstr("Size");
    // SAFETY: `t` is NUL-terminated and alive; `p` is writable.
    let st = unsafe { iron_app_new(t.as_ptr(), 0, 240, &mut p) };
    assert_eq!(st, IRON_ERR_INVALID);
    assert!(p.is_null());
}

#[test]
fn free_of_null_is_a_no_op() {
    // SAFETY: NULL is explicitly allowed by `iron_app_free`.
    unsafe { iron_app_free(ptr::null_mut()) };
}

#[test]
fn load_json_ok_parse_and_schema_errors() {
    let h = new_app("Load");
    assert_eq!(load_json(h.0, SCREEN), IRON_OK);

    assert_eq!(load_json(h.0, "{\n\"a\": }"), IRON_ERR_PARSE);
    assert!(last_error().contains("line 2"), "{}", last_error());

    let bad = r#"{"state":{"n":1},"pages":[{"id":"a","root":{"type":"column","children":[{"type":"buttn"}]}}]}"#;
    assert_eq!(load_json(h.0, bad), IRON_ERR_SCHEMA);
    assert!(
        last_error().contains("children[0].type"),
        "message lacks the path: {}",
        last_error()
    );
}

#[test]
fn load_toml_works() {
    let h = new_app("Toml");
    let toml = "version = 1\ntitle = \"T\"\n[state]\nname = \"Ana\"\n[[pages]]\nid = \"home\"\n[pages.root]\ntype = \"text\"\nbind = \"name\"\n";
    let c = cstr(toml);
    // SAFETY: `h.0` is live; `c` is NUL-terminated and alive.
    let st = unsafe { iron_app_load_toml(h.0, c.as_ptr()) };
    assert_eq!(st, IRON_OK, "{}", last_error());
    assert_eq!(get_text(h.0, "name").as_deref(), Ok("Ana"));
}

#[test]
fn load_file_reads_a_json_screen_from_disk() {
    let h = new_app("File");
    let path = std::env::temp_dir().join(format!("iron_ffi_abi_{}.json", std::process::id()));
    let json = SCREEN.replace("\"name\": \"\"", "\"name\": \"Disk\"");
    assert!(std::fs::write(&path, json).is_ok());
    let c = cstr(&path.to_string_lossy());
    // SAFETY: `h.0` is live; `c` is NUL-terminated and alive.
    let st = unsafe { iron_app_load_file(h.0, c.as_ptr()) };
    let value = get_text(h.0, "name");
    let _ = std::fs::remove_file(&path);
    assert_eq!(st, IRON_OK, "{}", last_error());
    assert_eq!(value.as_deref(), Ok("Disk"));

    let missing = cstr("definitely/not/here/screen.json");
    // SAFETY: `h.0` is live; `missing` is NUL-terminated and alive.
    let st = unsafe { iron_app_load_file(h.0, missing.as_ptr()) };
    assert_eq!(st, IRON_ERR_IO);
}

#[test]
fn hot_reload_flag_is_accepted() {
    let h = new_app("Reload");
    // SAFETY: `h.0` is a live handle of this test.
    assert_eq!(unsafe { iron_app_set_hot_reload(h.0, 1) }, IRON_OK);
    assert_eq!(load_json(h.0, SCREEN), IRON_OK);
}

#[test]
fn values_round_trip() {
    let h = new_app("Values");
    assert_eq!(load_json(h.0, SCREEN), IRON_OK);

    assert_eq!(set_text(h.0, "name", "Ana"), IRON_OK);
    assert_eq!(get_text(h.0, "name").as_deref(), Ok("Ana"));

    assert_eq!(set_bool(h.0, "agree", 1), IRON_OK);
    assert_eq!(get_bool(h.0, "agree"), Ok(1));
    assert_eq!(get_text(h.0, "agree").as_deref(), Ok("true"));

    assert_eq!(set_number(h.0, "volume", 75.5), IRON_OK);
    assert_eq!(get_number(h.0, "volume"), Ok(75.5));
}

#[test]
fn wrong_type_is_reported() {
    let h = new_app("Types");
    assert_eq!(load_json(h.0, SCREEN), IRON_OK);
    assert_eq!(set_bool(h.0, "name", 1), IRON_ERR_TYPE);
    assert_eq!(get_bool(h.0, "name"), Err(IRON_ERR_TYPE));
    assert_eq!(set_number(h.0, "agree", 1.0), IRON_ERR_TYPE);
    assert_eq!(get_number(h.0, "name"), Err(IRON_ERR_TYPE));
}

#[test]
fn unknown_key_is_not_found() {
    let h = new_app("Keys");
    assert_eq!(load_json(h.0, SCREEN), IRON_OK);
    assert_eq!(set_text(h.0, "missing", "x"), IRON_ERR_NOT_FOUND);
    assert_eq!(get_text(h.0, "missing"), Err(IRON_ERR_NOT_FOUND));
}

#[test]
fn truncation_never_splits_a_utf8_character() {
    let h = new_app("Utf8");
    assert_eq!(load_json(h.0, SCREEN), IRON_OK);
    // "Ação": 3 bytes of room = 2 of text, which would cut the "ç" in half.
    assert_eq!(set_text(h.0, "name", "Ação"), IRON_OK);
    let mut buf: Vec<c_char> = vec![9; 3];
    let mut len = 0usize;
    let k = cstr("name");
    // SAFETY: `h.0` is live; `k` is NUL-terminated; `buf` is writable for 3 bytes.
    let st = unsafe { iron_app_get_text(h.0, k.as_ptr(), buf.as_mut_ptr(), buf.len(), &mut len) };
    assert_eq!(st, IRON_ERR_BUFFER);
    assert_eq!(len, "Ação".len());
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let bytes: Vec<u8> = buf[..end].iter().map(|&c| c as u8).collect();
    assert_eq!(
        std::str::from_utf8(&bytes),
        Ok("A"),
        "copy stays valid UTF-8"
    );
}

#[test]
fn get_text_reports_buffer_too_small_and_truncates() {
    let h = new_app("Buffer");
    assert_eq!(load_json(h.0, SCREEN), IRON_OK);
    assert_eq!(set_text(h.0, "name", "Ana Maria"), IRON_OK);

    let mut buf: Vec<c_char> = vec![9; 4];
    let mut len = 0usize;
    let k = cstr("name");
    // SAFETY: `h.0` is live; `k` is NUL-terminated; `buf` is writable for 4 bytes.
    let st = unsafe { iron_app_get_text(h.0, k.as_ptr(), buf.as_mut_ptr(), buf.len(), &mut len) };
    assert_eq!(st, IRON_ERR_BUFFER);
    assert_eq!(len, 9, "out_len must hold the full length");
    assert_eq!(buf[3], 0, "truncated copy is NUL-terminated");
    assert_eq!(read_c(&buf), "Ana");

    // A NULL buffer with capacity 0 only reports the length.
    let mut len0 = 0usize;
    // SAFETY: NULL with cap 0 is allowed; `len0` is writable.
    let st = unsafe { iron_app_get_text(h.0, k.as_ptr(), ptr::null_mut(), 0, &mut len0) };
    assert_eq!(st, IRON_ERR_BUFFER);
    assert_eq!(len0, 9);

    // Exactly enough room succeeds.
    assert_eq!(get_text(h.0, "name").as_deref(), Ok("Ana Maria"));
}

#[test]
fn callback_receives_click_with_source_action_and_user_data() {
    let h = new_app("Events");
    assert_eq!(load_json(h.0, SCREEN), IRON_OK);
    let mut probe = Probe::default();
    let ud = (&mut probe as *mut Probe).cast::<c_void>();
    // SAFETY: `h.0` is live; `probe` outlives the callback registration (it is
    // unregistered below before the probe is read).
    let st = unsafe { iron_app_set_callback(h.0, Some(probe_cb), ud) };
    assert_eq!(st, IRON_OK);

    assert_eq!(activate(h.0, "save"), IRON_OK);
    assert_eq!(probe.events.len(), 1, "{:?}", probe.events);
    let (kind, source, action, _value) = &probe.events[0];
    assert_eq!(*kind, IRON_EVENT_CLICK);
    assert_eq!(source, "save");
    assert_eq!(action, "save");
    assert_eq!(probe.user_data, ud as usize);

    assert_eq!(activate(h.0, "nope"), IRON_ERR_NOT_FOUND);

    // NULL removes the callback.
    // SAFETY: `h.0` is live; NULL removes the callback.
    let st = unsafe { iron_app_set_callback(h.0, None, ptr::null_mut()) };
    assert_eq!(st, IRON_OK);
    assert_eq!(activate(h.0, "save"), IRON_OK);
    assert_eq!(probe.events.len(), 1);
}

#[test]
fn callback_may_call_back_into_the_library() {
    let h = new_app("Reentrant");
    assert_eq!(load_json(h.0, SCREEN), IRON_OK);
    let mut probe = Probe::default();
    let ud = (&mut probe as *mut Probe).cast::<c_void>();
    // SAFETY: `h.0` is live; `probe` outlives the registration.
    let _ = unsafe { iron_app_set_callback(h.0, Some(probe_cb), ud) };

    assert_eq!(activate(h.0, "reenter"), IRON_OK);
    assert_eq!(probe.reentrant_status, Some(IRON_OK));
    assert_eq!(get_text(h.0, "name").as_deref(), Ok("from callback"));
    assert_eq!(probe.events.len(), 1);
}

#[test]
fn free_inside_a_callback_is_refused_and_app_stays_usable() {
    let h = new_app("Free");
    assert_eq!(load_json(h.0, SCREEN), IRON_OK);
    let mut probe = Probe::default();
    let ud = (&mut probe as *mut Probe).cast::<c_void>();
    // SAFETY: `h.0` is live; `probe` outlives the registration.
    let _ = unsafe { iron_app_set_callback(h.0, Some(probe_cb), ud) };

    assert_eq!(activate(h.0, "free"), IRON_OK);
    assert!(probe.free_called, "the callback ran");
    // The free was refused: the handle is still valid and usable.
    assert_eq!(set_text(h.0, "name", "alive"), IRON_OK);
    assert_eq!(get_text(h.0, "name").as_deref(), Ok("alive"));
}

#[test]
fn navigate_and_current_page() {
    let h = new_app("Nav");
    assert_eq!(load_json(h.0, SCREEN), IRON_OK);
    assert_eq!(current_page(h.0).as_deref(), Ok("home"));
    assert_eq!(navigate(h.0, "settings"), IRON_OK);
    assert_eq!(current_page(h.0).as_deref(), Ok("settings"));
    assert_eq!(navigate(h.0, "home"), IRON_OK);
    assert_eq!(activate(h.0, "go"), IRON_OK);
    assert_eq!(current_page(h.0).as_deref(), Ok("settings"));
    assert_eq!(navigate(h.0, "nope"), IRON_ERR_NOT_FOUND);
}

#[test]
fn theme_setters_before_and_after_load() {
    let h = new_app("Theme");
    let p = h.0;
    // Before a screen exists: calls are queued and validated.
    // SAFETY: `p` is live; each call only reads its scalar arguments.
    unsafe {
        assert_eq!(iron_app_set_theme_seed(p, 0x0038_6A20), IRON_OK);
        assert_eq!(iron_app_set_dark(p, 1), IRON_OK);
        assert_eq!(iron_app_set_theme_variant(p, 2), IRON_OK);
        assert_eq!(iron_app_set_contrast(p, 2), IRON_OK);
        assert_eq!(iron_app_set_theme_preset(p, ptr::null()), IRON_OK);
        assert_eq!(iron_app_set_theme_variant(p, 99), IRON_ERR_INVALID);
        assert_eq!(iron_app_set_contrast(p, 7), IRON_ERR_INVALID);
        assert_eq!(iron_app_set_theme_seed(p, 0x0100_0000), IRON_ERR_INVALID);
    }
    let bad = cstr("no-such-preset");
    // SAFETY: `p` is live; `bad` is NUL-terminated and alive.
    let rc = unsafe { iron_app_set_theme_preset(p, bad.as_ptr()) };
    assert_eq!(rc, IRON_ERR_NOT_FOUND);

    // After a screen exists: the same rules apply.
    assert_eq!(load_json(p, SCREEN), IRON_OK);
    // SAFETY: `p` is live; each call only reads its scalar arguments.
    unsafe {
        assert_eq!(iron_app_set_theme_seed(p, 0x0038_6A20), IRON_OK);
        assert_eq!(iron_app_set_dark(p, 0), IRON_OK);
        assert_eq!(iron_app_set_theme_variant(p, 8), IRON_OK);
        assert_eq!(iron_app_set_theme_variant(p, 9), IRON_ERR_INVALID);
        assert_eq!(iron_app_set_contrast(p, 1), IRON_OK);
    }
    // SAFETY: `p` is live; `bad` is NUL-terminated and alive.
    let rc = unsafe { iron_app_set_theme_preset(p, bad.as_ptr()) };
    assert_eq!(rc, IRON_ERR_NOT_FOUND);
}

#[test]
fn calls_from_another_thread_are_refused() {
    let h = new_app("Thread");
    assert_eq!(load_json(h.0, SCREEN), IRON_OK);
    let addr = h.0 as usize;
    let status = std::thread::spawn(move || {
        let p = addr as *mut IronApp;
        let k = cstr("name");
        let v = cstr("other thread");
        // SAFETY: the handle is still alive (the test thread waits on this
        // thread); the call must be refused without touching the app.
        unsafe { iron_app_set_text(p, k.as_ptr(), v.as_ptr()) }
    })
    .join()
    .unwrap_or(-1);
    assert_eq!(status, IRON_ERR_THREAD);
    assert_eq!(get_text(h.0, "name").as_deref(), Ok(""));
}

#[test]
fn calls_without_a_screen_report_no_screen() {
    let h = new_app("Empty");
    assert_eq!(set_text(h.0, "name", "x"), IRON_ERR_NO_SCREEN);
    assert_eq!(activate(h.0, "save"), IRON_ERR_NO_SCREEN);
    assert_eq!(navigate(h.0, "home"), IRON_ERR_NO_SCREEN);
    assert_eq!(current_page(h.0), Err(IRON_ERR_NO_SCREEN));
    assert_eq!(get_bool(h.0, "agree"), Err(IRON_ERR_NO_SCREEN));
    assert!(last_error().contains("no screen"), "{}", last_error());
}

/// The C ABI reads the layout fields of a screen, and reports a bad
/// one with its path.
#[test]
fn load_json_accepts_the_layout_fields() {
    let h = new_app("Layout");
    let screen = r#"{"version": 1, "root": {"type": "row", "width": "50%", "grow": 1,
      "padding": {"start": 16, "vertical": 8}, "justify_content": "space_between",
      "children": [
        {"type": "text", "text": "a", "align_self": "center", "margin": {"end": 4}},
        {"type": "column", "position": "absolute", "inset": {"top": 0, "end": 0},
         "width": 24, "aspect_ratio": 1, "display": "none"}
      ]}}"#;
    assert_eq!(load_json(h.0, screen), IRON_OK, "{}", last_error());
    let bad = r#"{"root": {"type": "row", "justify_content": "middle"}}"#;
    assert_eq!(load_json(h.0, bad), IRON_ERR_SCHEMA);
    assert!(
        last_error().contains("root.justify_content"),
        "message lacks the path: {}",
        last_error()
    );
}

/// A second free, or any use after the free, is reported as
/// IRON_ERR_INVALID instead of being undefined behavior.
#[test]
fn use_after_free_and_double_free_are_reported_not_undefined() {
    let mut p: *mut IronApp = ptr::null_mut();
    let t = cstr("Stale");
    // SAFETY: `t` is NUL-terminated and alive; `p` is a valid out pointer.
    let st = unsafe { iron_app_new(t.as_ptr(), 320, 240, &mut p) };
    assert_eq!(st, IRON_OK);
    // SAFETY: `p` is live; this is its one legitimate free.
    unsafe { iron_app_free(p) };
    // The following calls break the contract on purpose: the library must
    // answer with a status instead of touching freed memory.
    assert_eq!(load_json(p, SCREEN), IRON_ERR_INVALID, "use after free");
    assert!(stale_refusal(&last_error()), "{}", last_error());
    // SAFETY: deliberate contract violation under test (second free).
    unsafe { iron_app_free(p) };
    assert!(stale_refusal(&last_error()), "{}", last_error());
}

/// The tests run in parallel, so the allocator may hand the freed address to
/// an app another test thread creates meanwhile. The stale pointer then names
/// a live app of another thread, and the library refuses it for that reason:
/// still a reported error, never a touch of someone else's app.
fn stale_refusal(message: &str) -> bool {
    message.contains("not a live") || message.contains("other than the one that created it")
}

/// `cap == 0` writes nothing and reports the length, also for empty text.
#[test]
fn zero_capacity_reports_the_length_even_for_empty_text() {
    let h = new_app("Cap0");
    assert_eq!(load_json(h.0, SCREEN), IRON_OK);
    let k = cstr("name"); // state "name" is ""
    let mut len = 7usize;
    // SAFETY: NULL with cap 0 is allowed; `len` is writable.
    let st = unsafe { iron_app_get_text(h.0, k.as_ptr(), ptr::null_mut(), 0, &mut len) };
    assert_eq!(st, IRON_ERR_BUFFER);
    assert_eq!(len, 0);
}

/// The status of `iron_app_free` (a void function) is readable.
#[test]
fn last_status_reports_the_outcome_of_a_void_free() {
    assert_eq!(iron_last_status(), IRON_OK);
    let h = new_app("Status");
    assert_eq!(iron_last_status(), IRON_OK);
    // SAFETY: NULL is allowed.
    let _ = unsafe { iron_app_set_dark(ptr::null_mut(), 1) };
    assert_eq!(iron_last_status(), IRON_ERR_NULL);
    let raw = h.0 as usize;
    // Freeing from another thread is refused with IRON_ERR_THREAD, and that
    // thread can read the status.
    let status = std::thread::spawn(move || {
        // SAFETY: the handle is live; the call is refused before any access.
        unsafe { iron_app_free(raw as *mut IronApp) };
        iron_last_status()
    })
    .join()
    .unwrap_or(-1);
    assert_eq!(status, IRON_ERR_THREAD);
}

/// Every pointer argument of every function,
/// passed as NULL, gives `IRON_ERR_NULL` with a message naming it, and
/// nothing is written. A buffer that is NULL with a non-zero capacity is
/// refused as well (the function never writes through it). A larger
/// capacity than the real buffer, or text without its NUL, break the C
/// contract itself (undefined behaviour in the caller), so they are not
/// cases a test can run.
#[test]
fn every_null_pointer_argument_is_refused() {
    let h = new_app("Nulls");
    assert_eq!(load_json(h.0, SCREEN), IRON_OK);
    let app = h.0;
    let null_app: *mut IronApp = ptr::null_mut();
    let key = cstr("name");
    let value = cstr("x");
    let page = cstr("home");
    let mut buf = [0 as c_char; 16];
    let mut len = 0usize;
    let mut b = 0;
    let mut n = 0.0f64;
    let k = key.as_ptr();
    let v = value.as_ptr();
    let nul: *const c_char = ptr::null();
    // SAFETY: every pointer is either NULL (the case under test) or valid
    // for the call: `app` is live, the strings are NUL-terminated, the
    // outputs are writable and `buf` holds 16 bytes.
    let cases: Vec<(&str, IronStatus)> = unsafe {
        vec![
            ("load_json app", iron_app_load_json(null_app, v)),
            ("load_json json", iron_app_load_json(app, nul)),
            ("load_toml app", iron_app_load_toml(null_app, v)),
            ("load_toml toml", iron_app_load_toml(app, nul)),
            ("load_file app", iron_app_load_file(null_app, v)),
            ("load_file path", iron_app_load_file(app, nul)),
            ("set_hot_reload app", iron_app_set_hot_reload(null_app, 1)),
            (
                "set_callback app",
                iron_app_set_callback(null_app, None, ptr::null_mut()),
            ),
            ("activate app", iron_app_activate(null_app, k)),
            ("activate id", iron_app_activate(app, nul)),
            ("set_text app", iron_app_set_text(null_app, k, v)),
            ("set_text key", iron_app_set_text(app, nul, v)),
            ("set_text value", iron_app_set_text(app, k, nul)),
            ("set_bool app", iron_app_set_bool(null_app, k, 1)),
            ("set_bool key", iron_app_set_bool(app, nul, 1)),
            ("set_number app", iron_app_set_number(null_app, k, 1.0)),
            ("set_number key", iron_app_set_number(app, nul, 1.0)),
            (
                "get_text app",
                iron_app_get_text(null_app, k, buf.as_mut_ptr(), 16, &mut len),
            ),
            (
                "get_text key",
                iron_app_get_text(app, nul, buf.as_mut_ptr(), 16, &mut len),
            ),
            (
                "get_text buf",
                iron_app_get_text(app, k, ptr::null_mut(), 16, &mut len),
            ),
            ("get_bool app", iron_app_get_bool(null_app, k, &mut b)),
            ("get_bool key", iron_app_get_bool(app, nul, &mut b)),
            ("get_bool out", iron_app_get_bool(app, k, ptr::null_mut())),
            ("get_number app", iron_app_get_number(null_app, k, &mut n)),
            ("get_number key", iron_app_get_number(app, nul, &mut n)),
            (
                "get_number out",
                iron_app_get_number(app, k, ptr::null_mut()),
            ),
            ("navigate app", iron_app_navigate(null_app, page.as_ptr())),
            ("navigate id", iron_app_navigate(app, nul)),
            (
                "current_page app",
                iron_app_current_page(null_app, buf.as_mut_ptr(), 16, &mut len),
            ),
            (
                "current_page buf",
                iron_app_current_page(app, ptr::null_mut(), 16, &mut len),
            ),
            (
                "set_theme_seed app",
                iron_app_set_theme_seed(null_app, 0x6750A4),
            ),
            (
                "set_theme_variant app",
                iron_app_set_theme_variant(null_app, 0),
            ),
            ("set_dark app", iron_app_set_dark(null_app, 1)),
            ("set_contrast app", iron_app_set_contrast(null_app, 0)),
            (
                "set_theme_preset app",
                iron_app_set_theme_preset(null_app, nul),
            ),
            ("run app", iron_app_run(null_app)),
            ("request_exit app", iron_app_request_exit(null_app)),
        ]
    };
    let wrong: Vec<String> = cases
        .iter()
        .filter(|(_, st)| *st != IRON_ERR_NULL)
        .map(|(name, st)| format!("{name}: status {st}"))
        .collect();
    assert!(
        wrong.is_empty(),
        "not refused as NULL:\n{}",
        wrong.join("\n")
    );
    assert!(
        buf.iter().all(|c| *c == 0),
        "a refused call wrote the buffer"
    );
    // A NULL buffer with capacity 0 only asks for the length (the contract).
    // SAFETY: NULL with cap 0 is allowed; `len` is writable.
    let st = unsafe { iron_app_get_text(app, k, ptr::null_mut(), 0, &mut len) };
    assert_eq!(st, IRON_ERR_BUFFER);
    // The library still works after every refusal.
    assert_eq!(set_text(app, "name", "ok"), IRON_OK);
    assert_eq!(get_text(app, "name").as_deref(), Ok("ok"));
}
