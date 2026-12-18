//! The `extern "C"` entry points. The only module of the crate with
//! `unsafe`; each block states the invariant that makes it sound. The safe
//! logic lives in `iron_engine_ui::declarative`, so this file only converts
//! pointers, strings and status codes.
#![allow(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

use iron_engine_ui::declarative::{
    load, load_str, variant_from_index, Event, Format, ScreenLoadError, Session, SessionError,
};
use iron_engine_ui::design::color::{Argb, ContrastLevel};
use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;

/// Status codes (`IronStatus` in the header).
pub type IronStatus = c_int;
/// Success.
pub const IRON_OK: IronStatus = 0;
/// A required pointer argument was null.
pub const IRON_ERR_NULL: IronStatus = 1;
/// A string argument was not valid UTF-8.
pub const IRON_ERR_UTF8: IronStatus = 2;
/// The document could not be parsed.
pub const IRON_ERR_PARSE: IronStatus = 3;
/// The document failed schema validation.
pub const IRON_ERR_SCHEMA: IronStatus = 4;
/// A referenced id or path was not found.
pub const IRON_ERR_NOT_FOUND: IronStatus = 5;
/// A value had an unexpected type.
pub const IRON_ERR_TYPE: IronStatus = 6;
/// The call came from a thread that does not own the app.
pub const IRON_ERR_THREAD: IronStatus = 7;
/// No screen or display is available.
pub const IRON_ERR_NO_SCREEN: IronStatus = 8;
/// The caller's output buffer is too small.
pub const IRON_ERR_BUFFER: IronStatus = 9;
/// An I/O error occurred.
pub const IRON_ERR_IO: IronStatus = 10;
/// The runtime failed to start or run.
pub const IRON_ERR_RUNTIME: IronStatus = 11;
/// A Rust panic was caught at the FFI boundary.
pub const IRON_ERR_PANIC: IronStatus = 12;
/// An argument was invalid.
pub const IRON_ERR_INVALID: IronStatus = 13;
/// The app is busy and cannot handle the request now.
pub const IRON_ERR_BUSY: IronStatus = 14;

/// Event kinds (`IronEventKind`), same values as `declarative::EventKind`.
pub const IRON_EVENT_CLICK: u32 = 1;
/// Change event.
pub const IRON_EVENT_CHANGE: u32 = 2;
/// Submit event.
pub const IRON_EVENT_SUBMIT: u32 = 3;
/// Navigate event.
pub const IRON_EVENT_NAVIGATE: u32 = 4;

/// Event passed to the callback; the strings live only during the call.
#[repr(C)]
#[derive(Debug)]
pub struct IronEvent {
    /// Event kind, one of the IRON_EVENT_* values.
    pub kind: u32,
    /// Source name of the event; valid only during the callback.
    pub source: *const c_char,
    /// Action name; valid only during the callback.
    pub action: *const c_char,
    /// Value payload, or null; valid only during the callback.
    pub value: *const c_char,
}

/// `void (*)(IronApp *app, const IronEvent *event, void *user_data)`.
pub type IronEventCallback = Option<
    unsafe extern "C" fn(app: *mut IronApp, event: *const IronEvent, user_data: *mut c_void),
>;

/// Opaque application handle.
pub struct IronApp {
    title: String,
    width: u32,
    height: u32,
    session: RefCell<Option<Session>>,
    /// Theme calls made before a screen exists, applied on load.
    pending_theme: RefCell<Vec<ThemeEdit>>,
    file: RefCell<Option<PathBuf>>,
    hot_reload: Cell<bool>,
    callback: Rc<Cell<CallbackSlot>>,
    /// Callbacks currently running (re-entrancy depth).
    in_callback: Rc<Cell<u32>>,
    running: Cell<bool>,
}

impl std::fmt::Debug for IronApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IronApp")
            .field("title", &self.title)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy)]
struct CallbackSlot {
    cb: IronEventCallback,
    user_data: *mut c_void,
}

#[derive(Clone)]
enum ThemeEdit {
    Seed(Argb),
    Variant(iron_engine_ui::design::color::Variant),
    Dark(bool),
    Preset(Option<String>),
    Contrast(ContrastLevel),
}

/// The winit event loop can be created once per process.
static RAN: AtomicBool = AtomicBool::new(false);

iron_thread_store::thread_store! {
    static LAST_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
    static LAST_STATUS: Cell<IronStatus> = const { Cell::new(IRON_OK) };
}

fn set_error(message: impl Into<String>) {
    LAST_ERROR.with(|e| *e.borrow_mut() = message.into());
}

/// Handles returned by `iron_app_new` and not yet freed, with the thread that
/// owns each. Lets every entry point refuse a stale or foreign pointer (a
/// second free, a use after free) with `IRON_ERR_INVALID` instead of
/// dereferencing it. A handful of entries at most, so a `Vec` scan is enough;
/// the lock is never held while the app is used.
static LIVE: Mutex<Vec<(usize, ThreadId)>> = Mutex::new(Vec::new());

fn live() -> MutexGuard<'static, Vec<(usize, ThreadId)>> {
    LIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

type Outcome = Result<(), (IronStatus, String)>;

fn fail<T>(status: IronStatus, message: impl Into<String>) -> Result<T, (IronStatus, String)> {
    Err((status, message.into()))
}

/// Runs `f`, converting errors and panics to a status code.
fn guard(f: impl FnOnce() -> Outcome) -> IronStatus {
    let status = match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(())) => {
            set_error("");
            IRON_OK
        }
        Ok(Err((status, message))) => {
            set_error(message);
            status
        }
        Err(payload) => {
            let message =
                iron_engine_runtime::common::panic_text(payload.as_ref()).unwrap_or("panic");
            set_error(format!("internal panic: {message}"));
            IRON_ERR_PANIC
        }
    };
    LAST_STATUS.with(|s| s.set(status));
    status
}

/// Borrows `app` after the null and thread checks.
///
/// # Safety
/// `app` is null or a pointer returned by `iron_app_new`. A pointer that was
/// already freed (or never came from `iron_app_new`) is refused through the
/// `LIVE` registry before it is dereferenced, as long as its address was not
/// handed out again to a newer app.
unsafe fn app_ref<'a>(app: *const IronApp) -> Result<&'a IronApp, (IronStatus, String)> {
    if app.is_null() {
        return fail(IRON_ERR_NULL, "app is NULL");
    }
    let owner = live()
        .iter()
        .find(|(addr, _)| *addr == app as usize)
        .map(|(_, thread)| *thread);
    let Some(owner) = owner else {
        return fail(
            IRON_ERR_INVALID,
            "app is not a live IronApp (already freed, or not created by iron_app_new)",
        );
    };
    if std::thread::current().id() != owner {
        return fail(
            IRON_ERR_THREAD,
            "IronApp used from a thread other than the one that created it",
        );
    }
    // SAFETY: the registry holds `app`, so it is a `Box<IronApp>` leaked with
    // `Box::into_raw` by `iron_app_new` and not freed yet; the thread check
    // above makes this the owning thread, the only one that can free it. Only
    // shared references are ever created; all mutation goes through `Cell`
    // and `RefCell`.
    Ok(unsafe { &*app })
}

/// Copies a borrowed C string.
///
/// # Safety
/// `ptr` is null or points to a NUL-terminated string valid for this call.
unsafe fn text_arg(ptr: *const c_char, name: &str) -> Result<String, (IronStatus, String)> {
    if ptr.is_null() {
        return fail(IRON_ERR_NULL, format!("{name} is NULL"));
    }
    // SAFETY: non-null and, per the caller's contract, NUL-terminated and
    // readable until the call returns; the bytes are copied before returning.
    let raw = unsafe { CStr::from_ptr(ptr) };
    raw.to_str()
        .map(str::to_owned)
        .map_err(|_| (IRON_ERR_UTF8, format!("{name} is not valid UTF-8")))
}

/// Writes `text` to a caller buffer (NUL-terminated, truncated if needed).
///
/// # Safety
/// `buf` is null (only when `cap` is 0) or writable for `cap` bytes;
/// `out_len` is null or writable.
unsafe fn write_out(text: &str, buf: *mut c_char, cap: usize, out_len: *mut usize) -> Outcome {
    if !out_len.is_null() {
        // SAFETY: non-null and writable per the contract.
        unsafe { out_len.write(text.len()) };
    }
    if cap > 0 {
        if buf.is_null() {
            return fail(IRON_ERR_NULL, "buffer is NULL");
        }
        // Truncate on a character boundary so the copy stays valid UTF-8.
        let mut n = text.len().min(cap - 1);
        while !text.is_char_boundary(n) {
            n -= 1;
        }
        // SAFETY: `buf` is writable for `cap` bytes and `n + 1 <= cap`; the
        // source is a distinct Rust string, so the ranges do not overlap.
        unsafe {
            std::ptr::copy_nonoverlapping(text.as_ptr(), buf.cast::<u8>(), n);
            buf.add(n).write(0);
        }
    }
    if text.len() >= cap {
        return fail(
            IRON_ERR_BUFFER,
            format!("buffer too small: need {} bytes", text.len() + 1),
        );
    }
    Ok(())
}

fn session_of(app: &IronApp) -> Result<Session, (IronStatus, String)> {
    app.session
        .borrow()
        .clone()
        .ok_or((IRON_ERR_NO_SCREEN, "no screen loaded".to_owned()))
}

fn map_session(e: SessionError) -> (IronStatus, String) {
    let status = match e {
        SessionError::WrongType { .. } => IRON_ERR_TYPE,
        _ => IRON_ERR_NOT_FOUND,
    };
    (status, e.to_string())
}

fn map_load(e: ScreenLoadError) -> (IronStatus, String) {
    let status = match e {
        ScreenLoadError::Io(_) | ScreenLoadError::TooLarge { .. } => IRON_ERR_IO,
        ScreenLoadError::UnknownFormat(_) => IRON_ERR_INVALID,
        ScreenLoadError::Json(_) | ScreenLoadError::Toml(_) => IRON_ERR_PARSE,
        ScreenLoadError::Schema(_) => IRON_ERR_SCHEMA,
        _ => IRON_ERR_INVALID,
    };
    (status, e.to_string())
}

fn apply_theme(session: &Session, edit: ThemeEdit) -> Outcome {
    session
        .update_theme(|t| match edit {
            ThemeEdit::Seed(seed) => t.seed = Some(seed),
            ThemeEdit::Variant(v) => t.variant = Some(v),
            ThemeEdit::Dark(d) => t.dark = Some(d),
            ThemeEdit::Preset(p) => t.preset = p,
            ThemeEdit::Contrast(c) => t.contrast = Some(c),
        })
        .map_err(map_session)
}

fn theme_edit(app: &IronApp, edit: ThemeEdit) -> Outcome {
    if let ThemeEdit::Preset(Some(id)) = &edit {
        if iron_engine_ui::design::ThemePreset::find(id).is_none() {
            return fail(IRON_ERR_NOT_FOUND, format!("unknown theme preset `{id}`"));
        }
    }
    let session = app.session.borrow().clone();
    match session {
        Some(session) => apply_theme(&session, edit),
        None => {
            app.pending_theme.borrow_mut().push(edit);
            Ok(())
        }
    }
}

/// Installs a freshly loaded screen (or swaps it in, keeping state).
fn install(
    app: &IronApp,
    app_ptr: *mut IronApp,
    screen: iron_engine_ui::declarative::Screen,
) -> Outcome {
    let existing = app.session.borrow().clone();
    if let Some(session) = existing {
        session.replace_screen(screen);
        return Ok(());
    }
    let session = Session::new(screen);
    for edit in app.pending_theme.borrow_mut().drain(..) {
        apply_theme(&session, edit)?;
    }
    let slot = Rc::clone(&app.callback);
    let depth = Rc::clone(&app.in_callback);
    let app_addr = app_ptr as usize;
    session.set_handler(move |event: &Event| deliver(app_addr, &slot, &depth, event));
    *app.session.borrow_mut() = Some(session);
    Ok(())
}

fn deliver(app_addr: usize, slot: &Cell<CallbackSlot>, depth: &Cell<u32>, event: &Event) {
    let CallbackSlot { cb, user_data } = slot.get();
    let Some(cb) = cb else { return };
    // Interior NULs cannot be represented in C; drop them.
    let c = |s: &str| CString::new(s.replace('\0', "")).unwrap_or_default();
    let (source, action, value) = (c(&event.source), c(&event.action), c(&event.value));
    let ev = IronEvent {
        kind: event.kind as u32,
        source: source.as_ptr(),
        action: action.as_ptr(),
        value: value.as_ptr(),
    };
    depth.set(depth.get() + 1);
    // The depth comes back down even if something unwinds through
    // here, so a handle whose run loop panicked can still be freed.
    let _restore = DepthGuard(depth);
    // SAFETY: `cb` was registered by the caller for this app with this
    // `user_data`; `app_addr` is the live handle that owns the session
    // running this handler (it cannot be freed while `depth > 0`); `ev` and
    // its strings outlive the call.
    unsafe { cb(app_addr as *mut IronApp, &ev, user_data) };
}

/// Lowers the callback depth when the delivery ends, however it ends.
struct DepthGuard<'a>(&'a Cell<u32>);

impl Drop for DepthGuard<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get().saturating_sub(1));
    }
}

// ---------------------------------------------------------------------------
// Library

/// `uint32_t iron_abi_version(void)`
#[no_mangle]
pub extern "C" fn iron_abi_version() -> u32 {
    crate::IRON_ABI_VERSION
}

/// `const char *iron_version(void)`: static, NUL-terminated.
#[no_mangle]
pub extern "C" fn iron_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast()
}

/// `size_t iron_last_error(char *buf, size_t cap)`: copies the last error of
/// this thread (empty after a success) and returns its length in bytes.
///
/// # Safety
/// `buf` is null or writable for `cap` bytes.
#[no_mangle]
pub unsafe extern "C" fn iron_last_error(buf: *mut c_char, cap: usize) -> usize {
    let message = LAST_ERROR.with(|e| e.borrow().clone());
    if cap > 0 && !buf.is_null() {
        // SAFETY: forwarded contract; the BUFFER status is irrelevant here
        // because the length is returned.
        let _ = unsafe { write_out(&message, buf, cap, std::ptr::null_mut()) };
    }
    message.len()
}

/// `IronStatus iron_last_status(void)`: the status of the last call on this
/// thread (`IRON_OK` before any call). It is how a caller reads the outcome of
/// `iron_app_free`, which returns nothing.
#[no_mangle]
pub extern "C" fn iron_last_status() -> IronStatus {
    LAST_STATUS.with(Cell::get)
}

// ---------------------------------------------------------------------------
// App lifetime

/// `IronStatus iron_app_new(const char *title, uint32_t width, uint32_t height, IronApp **out)`
///
/// # Safety
/// `title` is a NUL-terminated string; `out` is writable.
#[no_mangle]
pub unsafe extern "C" fn iron_app_new(
    title: *const c_char,
    width: u32,
    height: u32,
    out: *mut *mut IronApp,
) -> IronStatus {
    guard(|| {
        if out.is_null() {
            return fail(IRON_ERR_NULL, "out is NULL");
        }
        // SAFETY: forwarded contract.
        let title = unsafe { text_arg(title, "title") }?;
        if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
            return fail(IRON_ERR_INVALID, "width and height must be 1..=16384");
        }
        let app = Box::new(IronApp {
            title,
            width,
            height,
            session: RefCell::new(None),
            pending_theme: RefCell::new(Vec::new()),
            file: RefCell::new(None),
            hot_reload: Cell::new(false),
            callback: Rc::new(Cell::new(CallbackSlot {
                cb: None,
                user_data: std::ptr::null_mut(),
            })),
            in_callback: Rc::new(Cell::new(0)),
            running: Cell::new(false),
        });
        let raw = Box::into_raw(app);
        live().push((raw as usize, std::thread::current().id()));
        // SAFETY: `out` is non-null and writable per the contract.
        unsafe { out.write(raw) };
        Ok(())
    })
}

/// `void iron_app_free(IronApp *app)`: NULL is a no-op. Refused (the handle
/// stays valid) from another thread, inside a callback or while running; the
/// outcome is readable with `iron_last_status` / `iron_last_error`.
///
/// Contract: release each handle exactly once and never use it afterwards.
/// A second free or a later call with the stale pointer is detected through
/// the live-handle registry and answered with `IRON_ERR_INVALID` (best
/// effort: if the allocator gave the same address to a newer app, the stale
/// pointer is indistinguishable from it).
///
/// # Safety
/// `app` is null or a live handle; it must not be used after a successful free.
#[no_mangle]
pub unsafe extern "C" fn iron_app_free(app: *mut IronApp) {
    let _ = guard(|| {
        if app.is_null() {
            return Ok(());
        }
        // SAFETY: forwarded contract (thread checked inside).
        let r = unsafe { app_ref(app) }?;
        if r.in_callback.get() > 0 || r.running.get() {
            return fail(
                IRON_ERR_BUSY,
                "cannot free an app inside a callback or while it runs",
            );
        }
        // Unregister first: from here on the address is refused everywhere.
        live().retain(|(addr, _)| *addr != app as usize);
        // SAFETY: `app` came from `Box::into_raw` in `iron_app_new` (it was in
        // the registry), is not borrowed anywhere (no callback or run loop
        // active, checked above) and has just been unregistered, so no later
        // call can reach it.
        drop(unsafe { Box::from_raw(app) });
        Ok(())
    });
}

// ---------------------------------------------------------------------------
// Screens

fn load_text(app: *mut IronApp, text: *const c_char, format: Format) -> IronStatus {
    guard(|| {
        // SAFETY: the public wrappers forward their callers' contracts.
        let r = unsafe { app_ref(app) }?;
        // SAFETY: as above.
        let text = unsafe { text_arg(text, "text") }?;
        let screen = load_str(&text, format).map_err(map_load)?;
        install(r, app, screen)
    })
}

/// `IronStatus iron_app_load_json(IronApp *app, const char *json)`: loads (or
/// hot-swaps, keeping state) a declarative screen.
///
/// # Safety
/// `app` is a live handle; `json` a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn iron_app_load_json(app: *mut IronApp, json: *const c_char) -> IronStatus {
    load_text(app, json, Format::Json)
}

/// `IronStatus iron_app_load_toml(IronApp *app, const char *toml)`
///
/// # Safety
/// `app` is a live handle; `toml` a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn iron_app_load_toml(app: *mut IronApp, toml: *const c_char) -> IronStatus {
    load_text(app, toml, Format::Toml)
}

/// `IronStatus iron_app_load_file(IronApp *app, const char *path)`: `.json`
/// or `.toml`; remembered for hot reload.
///
/// # Safety
/// `app` is a live handle; `path` a NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn iron_app_load_file(app: *mut IronApp, path: *const c_char) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        // SAFETY: forwarded contract.
        let path = PathBuf::from(unsafe { text_arg(path, "path") }?);
        let screen = load(&path).map_err(map_load)?;
        install(r, app, screen)?;
        *r.file.borrow_mut() = Some(path);
        Ok(())
    })
}

/// `IronStatus iron_app_set_hot_reload(IronApp *app, int enabled)`: in debug
/// builds of the library, `iron_app_run` watches the file given to
/// `iron_app_load_file` and reloads it on save. No effect in release builds.
///
/// # Safety
/// `app` is a live handle.
#[no_mangle]
pub unsafe extern "C" fn iron_app_set_hot_reload(app: *mut IronApp, enabled: c_int) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        r.hot_reload.set(enabled != 0);
        Ok(())
    })
}

// ---------------------------------------------------------------------------
// Events

/// `IronStatus iron_app_set_callback(IronApp *app, IronEventCallback cb, void *user_data)`:
/// NULL `cb` removes it. `user_data` is passed back untouched.
///
/// # Safety
/// `app` is a live handle; `cb`, if not NULL, stays callable while set.
#[no_mangle]
pub unsafe extern "C" fn iron_app_set_callback(
    app: *mut IronApp,
    cb: IronEventCallback,
    user_data: *mut c_void,
) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        r.callback.set(CallbackSlot { cb, user_data });
        Ok(())
    })
}

/// `IronStatus iron_app_activate(IronApp *app, const char *node_id)`: presses
/// a button (same path as pointer, keyboard or screen reader).
///
/// # Safety
/// `app` is a live handle; `node_id` a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn iron_app_activate(
    app: *mut IronApp,
    node_id: *const c_char,
) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        // SAFETY: forwarded contract.
        let id = unsafe { text_arg(node_id, "node_id") }?;
        session_of(r)?.activate(&id).map_err(map_session)
    })
}

// ---------------------------------------------------------------------------
// Values

/// `IronStatus iron_app_set_text(IronApp *app, const char *key, const char *value)`
///
/// # Safety
/// `app` is a live handle; `key` and `value` NUL-terminated strings.
#[no_mangle]
pub unsafe extern "C" fn iron_app_set_text(
    app: *mut IronApp,
    key: *const c_char,
    value: *const c_char,
) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        // SAFETY: forwarded contract.
        let (key, value) = unsafe { (text_arg(key, "key")?, text_arg(value, "value")?) };
        session_of(r)?.set_text(&key, &value).map_err(map_session)
    })
}

/// `IronStatus iron_app_set_bool(IronApp *app, const char *key, int value)`
///
/// # Safety
/// `app` is a live handle; `key` a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn iron_app_set_bool(
    app: *mut IronApp,
    key: *const c_char,
    value: c_int,
) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        // SAFETY: forwarded contract.
        let key = unsafe { text_arg(key, "key") }?;
        session_of(r)?
            .set_bool(&key, value != 0)
            .map_err(map_session)
    })
}

/// `IronStatus iron_app_set_number(IronApp *app, const char *key, double value)`
///
/// # Safety
/// `app` is a live handle; `key` a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn iron_app_set_number(
    app: *mut IronApp,
    key: *const c_char,
    value: f64,
) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        // SAFETY: forwarded contract.
        let key = unsafe { text_arg(key, "key") }?;
        session_of(r)?.set_number(&key, value).map_err(map_session)
    })
}

/// `IronStatus iron_app_get_text(IronApp *app, const char *key, char *buf, size_t cap, size_t *out_len)`:
/// any value as text (`true`/`false`, numbers in shortest form).
///
/// # Safety
/// `app` is a live handle; `key` a NUL-terminated string; `buf` writable for
/// `cap` bytes (or NULL with `cap == 0`); `out_len` NULL or writable.
#[no_mangle]
pub unsafe extern "C" fn iron_app_get_text(
    app: *mut IronApp,
    key: *const c_char,
    buf: *mut c_char,
    cap: usize,
    out_len: *mut usize,
) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        // SAFETY: forwarded contract.
        let key = unsafe { text_arg(key, "key") }?;
        let text = session_of(r)?.get_text(&key).map_err(map_session)?;
        // SAFETY: forwarded contract.
        unsafe { write_out(&text, buf, cap, out_len) }
    })
}

/// `IronStatus iron_app_get_bool(IronApp *app, const char *key, int *out)`
///
/// # Safety
/// `app` is a live handle; `key` a NUL-terminated string; `out` writable.
#[no_mangle]
pub unsafe extern "C" fn iron_app_get_bool(
    app: *mut IronApp,
    key: *const c_char,
    out: *mut c_int,
) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        // SAFETY: forwarded contract.
        let key = unsafe { text_arg(key, "key") }?;
        if out.is_null() {
            return fail(IRON_ERR_NULL, "out is NULL");
        }
        let value = session_of(r)?.get_bool(&key).map_err(map_session)?;
        // SAFETY: non-null and writable per the contract.
        unsafe { out.write(c_int::from(value)) };
        Ok(())
    })
}

/// `IronStatus iron_app_get_number(IronApp *app, const char *key, double *out)`
///
/// # Safety
/// `app` is a live handle; `key` a NUL-terminated string; `out` writable.
#[no_mangle]
pub unsafe extern "C" fn iron_app_get_number(
    app: *mut IronApp,
    key: *const c_char,
    out: *mut f64,
) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        // SAFETY: forwarded contract.
        let key = unsafe { text_arg(key, "key") }?;
        if out.is_null() {
            return fail(IRON_ERR_NULL, "out is NULL");
        }
        let value = session_of(r)?.get_number(&key).map_err(map_session)?;
        // SAFETY: non-null and writable per the contract.
        unsafe { out.write(value) };
        Ok(())
    })
}

// ---------------------------------------------------------------------------
// Navigation

/// `IronStatus iron_app_navigate(IronApp *app, const char *page_id)`
///
/// # Safety
/// `app` is a live handle; `page_id` a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn iron_app_navigate(
    app: *mut IronApp,
    page_id: *const c_char,
) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        // SAFETY: forwarded contract.
        let page = unsafe { text_arg(page_id, "page_id") }?;
        session_of(r)?.navigate(&page).map_err(map_session)
    })
}

/// `IronStatus iron_app_current_page(IronApp *app, char *buf, size_t cap, size_t *out_len)`
///
/// # Safety
/// `app` is a live handle; `buf`/`out_len` as in `iron_app_get_text`.
#[no_mangle]
pub unsafe extern "C" fn iron_app_current_page(
    app: *mut IronApp,
    buf: *mut c_char,
    cap: usize,
    out_len: *mut usize,
) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        let page = session_of(r)?.current_page();
        // SAFETY: forwarded contract.
        unsafe { write_out(&page, buf, cap, out_len) }
    })
}

// ---------------------------------------------------------------------------
// Theme (before or after loading; applied live while running)

/// `IronStatus iron_app_set_theme_seed(IronApp *app, uint32_t rgb)`: `0xRRGGBB`.
///
/// # Safety
/// `app` is a live handle.
#[no_mangle]
pub unsafe extern "C" fn iron_app_set_theme_seed(app: *mut IronApp, rgb: u32) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        if rgb > 0x00FF_FFFF {
            return fail(IRON_ERR_INVALID, "seed is 0xRRGGBB");
        }
        theme_edit(r, ThemeEdit::Seed(Argb(0xFF00_0000 | rgb)))
    })
}

/// `IronStatus iron_app_set_theme_variant(IronApp *app, IronVariant variant)`
///
/// # Safety
/// `app` is a live handle.
#[no_mangle]
pub unsafe extern "C" fn iron_app_set_theme_variant(app: *mut IronApp, variant: u32) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        let v = variant_from_index(variant)
            .ok_or((IRON_ERR_INVALID, format!("unknown variant {variant}")))?;
        theme_edit(r, ThemeEdit::Variant(v))
    })
}

/// `IronStatus iron_app_set_dark(IronApp *app, int dark)`
///
/// # Safety
/// `app` is a live handle.
#[no_mangle]
pub unsafe extern "C" fn iron_app_set_dark(app: *mut IronApp, dark: c_int) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        theme_edit(r, ThemeEdit::Dark(dark != 0))
    })
}

/// `IronStatus iron_app_set_contrast(IronApp *app, IronContrast contrast)`:
/// 0 standard, 1 medium, 2 high.
///
/// # Safety
/// `app` is a live handle.
#[no_mangle]
pub unsafe extern "C" fn iron_app_set_contrast(app: *mut IronApp, contrast: u32) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        let level = match contrast {
            0 => ContrastLevel::Standard,
            1 => ContrastLevel::Medium,
            2 => ContrastLevel::High,
            _ => return fail(IRON_ERR_INVALID, "contrast is 0, 1 or 2"),
        };
        theme_edit(r, ThemeEdit::Contrast(level))
    })
}

/// `IronStatus iron_app_set_theme_preset(IronApp *app, const char *preset_id)`:
/// NULL clears the preset.
///
/// # Safety
/// `app` is a live handle; `preset_id` NULL or a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn iron_app_set_theme_preset(
    app: *mut IronApp,
    preset_id: *const c_char,
) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        let preset = if preset_id.is_null() {
            None
        } else {
            // SAFETY: non-null, forwarded contract.
            Some(unsafe { text_arg(preset_id, "preset_id") }?)
        };
        theme_edit(r, ThemeEdit::Preset(preset))
    })
}

// ---------------------------------------------------------------------------
// Run loop

/// `IronStatus iron_app_run(IronApp *app)`: opens the window and blocks
/// until it closes. Once per process (a winit limit).
///
/// # Safety
/// `app` is a live handle.
#[no_mangle]
pub unsafe extern "C" fn iron_app_run(app: *mut IronApp) -> IronStatus {
    // SAFETY: forwarded contract.
    unsafe {
        run_with(app, |session, title, width, height| {
            // The winit event loop can be created once per process.
            if RAN.swap(true, Ordering::SeqCst) {
                return fail(IRON_ERR_BUSY, "iron_app_run can be called once per process");
            }
            session
                .app_titled(title, width, height)
                .run()
                .map_err(|e| (IRON_ERR_RUNTIME, e.to_string()))
        })
    }
}

/// The body of [`iron_app_run`] around its event loop (`run_loop`: the
/// window and its loop in the real entry point). The panic
/// boundary of the run lives here, so it is the same for the window loop
/// and for a loop driven without a window. Everything the loop runs (the
/// widgets, the session's handlers, the delivery of events to the C
/// callback and the entry points that callback calls back into) is inside
/// `catch_unwind`: a panic there becomes `IRON_ERR_PANIC` with its message
/// in `iron_last_error`, and the handle comes back usable (not running, no
/// callback in progress) so the host can free it.
///
/// A C callback itself cannot unwind into Rust: a C++ exception or a
/// `longjmp` out of it is undefined behavior by the C ABI, as for any C
/// library (the header says so).
///
/// # Safety
/// `app` is a live handle.
unsafe fn run_with(
    app: *mut IronApp,
    run_loop: impl FnOnce(&Session, &str, u32, u32) -> Outcome,
) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        let session = session_of(r)?;
        if r.running.get() {
            return fail(IRON_ERR_BUSY, "the app is already running");
        }
        let title = if r.title.is_empty() {
            session.title()
        } else {
            r.title.clone()
        };
        let file = r.file.borrow().clone();
        let _watch = match (r.hot_reload.get(), file) {
            (true, Some(path)) => iron_engine_ui::declarative::watch(&session, path),
            _ => None,
        };
        r.running.set(true);
        let result = catch_unwind(AssertUnwindSafe(|| {
            run_loop(&session, &title, r.width, r.height)
        }));
        r.running.set(false);
        match result {
            Ok(outcome) => outcome,
            Err(payload) => {
                let message =
                    iron_engine_runtime::common::panic_text(payload.as_ref()).unwrap_or("panic");
                fail(
                    IRON_ERR_PANIC,
                    format!("internal panic in the run loop: {message}"),
                )
            }
        }
    })
}

/// `IronStatus iron_app_request_exit(IronApp *app)`: closes the window at the
/// next idle point (from a callback, for example).
///
/// # Safety
/// `app` is a live handle.
#[no_mangle]
pub unsafe extern "C" fn iron_app_request_exit(app: *mut IronApp) -> IronStatus {
    guard(|| {
        // SAFETY: forwarded contract.
        let r = unsafe { app_ref(app) }?;
        if !r.running.get() {
            return fail(IRON_ERR_RUNTIME, "the app is not running");
        }
        let handle = iron_engine_ui::prelude::current_main_handle()
            .ok_or((IRON_ERR_RUNTIME, "no host on this thread".to_owned()))?;
        handle
            .post(|ctx| ctx.request_exit())
            .map_err(|e| (IRON_ERR_RUNTIME, format!("{e:?}")))
    })
}

#[cfg(test)]
#[path = "abi_run_tests.rs"]
mod run_tests;
