//! Browser-backed contracts (wasm32 only). None of these types stores a JS
//! handle: each call asks `window` again, so they are `Send + Sync` as the
//! traits require (the browser main thread is the only thread anyway).
use crate::encoding::{decode_value, encode_value};
use crate::pending_copy::PendingCopy;
use iron_platform::{
    storage::check_key, Clipboard, ColorScheme, Feedback, FeedbackKind, KeyValueStorage,
    NativeWindowHandle, PlatformError, PlatformResult, PreferencesSubscription, StorageProvider,
    SystemPreferences, SystemPreferencesProvider, UrlOpener, WakeFn,
};
use js_sys::{Function, Reflect};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{MediaQueryList, Window};

fn window() -> PlatformResult<Window> {
    web_sys::window().ok_or_else(|| PlatformError::Failed("no window object".into()))
}

fn js_error(what: &str, error: &JsValue) -> PlatformError {
    let detail = error
        .as_string()
        .or_else(|| {
            Reflect::get(error, &JsValue::from_str("message"))
                .ok()
                .and_then(|m| m.as_string())
        })
        .unwrap_or_else(|| "unknown error".into());
    PlatformError::Failed(format!("{what}: {detail}"))
}

// ---------------------------------------------------------------- storage

/// `localStorage`, one key namespace per application (`iron:<app>:<key>`).
/// Synchronous and small (about 5 MB per origin): enough for settings and the
/// docking layout. OPFS/IndexedDB would be the answer for larger data.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalStorageProvider;

#[derive(Debug, Clone)]
struct LocalStorageKv {
    prefix: String,
}

fn local_storage() -> PlatformResult<web_sys::Storage> {
    window()?
        .local_storage()
        .map_err(|e| js_error("localStorage", &e))?
        .ok_or_else(|| PlatformError::Failed("localStorage is disabled by the browser".to_owned()))
}

impl StorageProvider for LocalStorageProvider {
    fn open(&self, application: &str) -> PlatformResult<Arc<dyn KeyValueStorage>> {
        if !iron_platform::storage::is_portable_component(application) {
            return Err(PlatformError::InvalidInput(
                "invalid application name".into(),
            ));
        }
        // Fail now, not at the first write, when storage is blocked.
        local_storage()?;
        Ok(Arc::new(LocalStorageKv {
            prefix: format!("iron:{application}:"),
        }))
    }
}

impl KeyValueStorage for LocalStorageKv {
    fn read(&self, key: &str) -> PlatformResult<Option<Vec<u8>>> {
        check_key(key)?;
        let stored = local_storage()?
            .get_item(&format!("{}{key}", self.prefix))
            .map_err(|e| js_error("localStorage.getItem", &e))?;
        match stored {
            None => Ok(None),
            Some(text) => decode_value(&text)
                .map(Some)
                .ok_or_else(|| PlatformError::Failed(format!("value of {key:?} is corrupted"))),
        }
    }

    fn write(&self, key: &str, value: &[u8]) -> PlatformResult<()> {
        check_key(key)?;
        // `setItem` replaces the value as one unit: old or new, never half.
        local_storage()?
            .set_item(&format!("{}{key}", self.prefix), &encode_value(value))
            .map_err(|e| js_error("localStorage.setItem (cota excedida?)", &e))
    }

    fn remove(&self, key: &str) -> PlatformResult<()> {
        check_key(key)?;
        local_storage()?
            .remove_item(&format!("{}{key}", self.prefix))
            .map_err(|e| js_error("localStorage.removeItem", &e))
    }
}

// ------------------------------------------------------------ preferences

fn media(window: &Window, query: &str) -> Option<MediaQueryList> {
    window.match_media(query).ok().flatten()
}

fn matches(window: &Window, query: &str) -> bool {
    media(window, query).is_some_and(|m| m.matches())
}

/// `matchMedia` and computed style: color scheme, reduced motion, contrast,
/// transparency and the root font size. Read when the window activates or a
/// subscription fires, not per frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserPreferences;

impl SystemPreferencesProvider for BrowserPreferences {
    fn read(&self) -> PlatformResult<SystemPreferences> {
        let window = window()?;
        let dark = matches(&window, "(prefers-color-scheme: dark)");
        let light = matches(&window, "(prefers-color-scheme: light)");
        // Unknown stays unknown: an old browser matches neither.
        let color_scheme = if dark {
            Some(ColorScheme::Dark)
        } else if light {
            Some(ColorScheme::Light)
        } else {
            None
        };
        let text_scale = window
            .document()
            .and_then(|d| d.document_element())
            .and_then(|root| window.get_computed_style(&root).ok().flatten())
            .and_then(|style| style.get_property_value("font-size").ok())
            .and_then(|size| size.trim_end_matches("px").parse::<f32>().ok())
            .filter(|px| *px > 0.0)
            .map(|px| px / 16.0);
        Ok(SystemPreferences {
            color_scheme,
            accent: None,
            reduced_motion: Some(matches(&window, "(prefers-reduced-motion: reduce)")),
            high_contrast: Some(
                matches(&window, "(forced-colors: active)")
                    || matches(&window, "(prefers-contrast: more)"),
            ),
            // `true` means "transparency allowed"; only a positive reduce is known.
            transparency: matches(&window, "(prefers-reduced-transparency: reduce)")
                .then_some(false),
            text_scale,
        })
    }

    fn subscribe(
        &self,
        _window: NativeWindowHandle,
        wake: WakeFn,
    ) -> PlatformResult<Box<dyn PreferencesSubscription>> {
        let window = window()?;
        // One closure for all queries, created once per subscription.
        let callback: Closure<dyn FnMut()> = Closure::new(move || wake());
        // The subscription owns the closure and every listener added so far,
        // so an error half-way drops it and its `Drop` removes them (no
        // listener is left calling into a freed closure).
        let mut subscription = MediaSubscription {
            lists: Vec::new(),
            callback,
        };
        for query in [
            "(prefers-color-scheme: dark)",
            "(prefers-reduced-motion: reduce)",
            "(forced-colors: active)",
            "(prefers-contrast: more)",
        ] {
            if let Some(list) = media(&window, query) {
                list.add_event_listener_with_callback(
                    "change",
                    subscription.callback.as_ref().unchecked_ref(),
                )
                .map_err(|e| js_error("matchMedia change", &e))?;
                subscription.lists.push(list);
            }
        }
        Ok(Box::new(subscription))
    }
}

struct MediaSubscription {
    lists: Vec<MediaQueryList>,
    callback: Closure<dyn FnMut()>,
}
impl std::fmt::Debug for MediaSubscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaSubscription")
            .field("queries", &self.lists.len())
            .finish()
    }
}
impl PreferencesSubscription for MediaSubscription {}
impl Drop for MediaSubscription {
    fn drop(&mut self) {
        for list in &self.lists {
            let _ = list.remove_event_listener_with_callback(
                "change",
                self.callback.as_ref().unchecked_ref(),
            );
        }
    }
}

// -------------------------------------------------------------- clipboard

/// Text clipboard. The browser's API is asynchronous and gated by a user
/// gesture, so the contract's synchronous `get_text` is served from a cache:
/// the last text this app copied, or the last text the page received in a
/// `paste` event. `set_text` also asks `navigator.clipboard.writeText` (a
/// promise that is not awaited; a refusal leaves only the internal copy).
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserClipboard;

static CACHE: Mutex<String> = Mutex::new(String::new());
/// Text the app copied and the page has not yet put on the system clipboard
/// through a `copy`/`cut` event (see [`take_pending_copy`]).
static PENDING_COPY: Mutex<PendingCopy> = Mutex::new(PendingCopy::new());

fn cache() -> std::sync::MutexGuard<'static, String> {
    CACHE.lock().unwrap_or_else(|p| p.into_inner())
}

/// Sets the clipboard text the engine will read next, as a `paste` event
/// delivers it. Does not touch the system clipboard.
pub fn store_clipboard_text(text: &str) {
    *cache() = text.to_owned();
}

/// Text the engine copied since the last call, if any. The text bridge hands
/// it to the browser from inside the `copy`/`cut` event of the same key press,
/// the one place the browser always allows a synchronous clipboard write.
pub fn take_pending_copy() -> Option<String> {
    PENDING_COPY
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take(now_ms())
}

/// Milliseconds since the epoch (`Date.now()`; no extra web-sys feature
/// needed). A clock jump only makes a pending copy expire sooner, never later
/// than the TTL of `crate::pending_copy`.
fn now_ms() -> f64 {
    js_sys::Date::now()
}

type PasteListener = Closure<dyn FnMut(web_sys::ClipboardEvent)>;

iron_thread_store::thread_store! {
    /// One closure for every refused `writeText`, created on first use.
    static WRITE_REFUSED: Closure<dyn FnMut(JsValue)> = Closure::new(|_: JsValue| {});
    static PASTE_LISTENER: RefCell<Option<PasteListener>> =
        const { RefCell::new(None) };
}

/// Starts caching `paste` events (idempotent). Called by the web host.
pub fn install_paste_listener() -> PlatformResult<()> {
    PASTE_LISTENER.with(|slot| {
        if slot.borrow().is_some() {
            return Ok(());
        }
        let document = window()?
            .document()
            .ok_or_else(|| PlatformError::Failed("no document".into()))?;
        let listener: PasteListener = Closure::new(|event: web_sys::ClipboardEvent| {
            if let Some(text) = event
                .clipboard_data()
                .and_then(|data| data.get_data("text/plain").ok())
            {
                *cache() = text;
            }
        });
        document
            .add_event_listener_with_callback("paste", listener.as_ref().unchecked_ref())
            .map_err(|e| js_error("paste listener", &e))?;
        *slot.borrow_mut() = Some(listener);
        Ok(())
    })
}

impl Clipboard for BrowserClipboard {
    fn clipboard_platform(&self) -> &'static str {
        "web"
    }

    fn get_text(&self) -> PlatformResult<String> {
        Ok(cache().clone())
    }

    fn set_text(&self, text: &str) -> PlatformResult<()> {
        *cache() = text.to_owned();
        PENDING_COPY
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .set(text, now_ms());
        let navigator = JsValue::from(window()?.navigator());
        let clipboard = Reflect::get(&navigator, &JsValue::from_str("clipboard"))
            .ok()
            .filter(|c| !c.is_undefined() && !c.is_null());
        if let Some(clipboard) = clipboard {
            if let Ok(write) = Reflect::get(&clipboard, &JsValue::from_str("writeText")) {
                if let Some(write) = write.dyn_ref::<Function>() {
                    // A refused write (no permission, insecure context, no
                    // focus) keeps the in-app copy working; the rejection is
                    // swallowed so the console reports no unhandled promise.
                    if let Ok(promise) = write.call1(&clipboard, &JsValue::from_str(text)) {
                        if let Ok(promise) = promise.dyn_into::<js_sys::Promise>() {
                            WRITE_REFUSED.with(|noop| {
                                let _ = promise.catch(noop);
                            });
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

// -------------------------------------------------------------------- URL

/// `window.open(url, "_blank", "noopener,noreferrer")` for a URL the trait already validated.
///
/// `Ok(())` means the request was issued, not that a tab opened. With
/// `noopener`, `window.open` returns `null` whether the tab opened or the
/// pop-up blocker refused it (an anchor click is blocked just as silently), so
/// the two cannot be told apart and a `null` is not reported as an error. Call
/// it from a user gesture (click, key press) for the browser to allow it.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserUrlOpener;

impl UrlOpener for BrowserUrlOpener {
    fn open_validated(&self, url: &str) -> PlatformResult<()> {
        window()?
            .open_with_url_and_target_and_features(url, "_blank", "noopener,noreferrer")
            .map(|_| ())
            .map_err(|e| js_error("window.open", &e))
    }
}

// --------------------------------------------------------------- feedback

/// Haptics through `navigator.vibrate`, with the patterns of
/// [`vibration_pattern`](crate::feedback_map::vibration_pattern). Browsers
/// without the Vibration API (Safari, Firefox on the desktop) answer
/// `Unsupported`; where it exists the browser ignores the call until the
/// user has interacted with the page, and on a device with no motor nothing
/// is felt. The page has no interface sounds of the system.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserFeedback;

/// The navigator, when it has `vibrate`.
fn vibrating_navigator() -> Option<web_sys::Navigator> {
    let navigator = web_sys::window()?.navigator();
    Reflect::has(&navigator, &JsValue::from_str("vibrate"))
        .unwrap_or(false)
        .then_some(navigator)
}

impl Feedback for BrowserFeedback {
    fn feedback_platform(&self) -> &'static str {
        crate::PLATFORM_NAME
    }

    fn supports_haptics(&self) -> bool {
        vibrating_navigator().is_some()
    }

    fn haptic(&self, kind: FeedbackKind) -> PlatformResult<()> {
        let navigator = vibrating_navigator()
            .ok_or_else(|| PlatformError::unsupported("haptics", crate::PLATFORM_NAME))?;
        let pattern = js_sys::Array::new();
        for step in crate::feedback_map::vibration_pattern(kind) {
            pattern.push(&JsValue::from_f64(f64::from(*step)));
        }
        // `false` means the browser refused it (no user gesture yet, or the
        // page is hidden): not an error.
        let _ = navigator.vibrate_with_pattern(&pattern);
        Ok(())
    }
}

// ---------------------------------------------------------------- dialogs

/// Browser dialogs. Open, save and message remain `Unsupported` (the
/// browser hands out handles, not paths); the text download uses a `Blob` and
/// an `<a download>` that is clicked programmatically.
///
/// File and folder selection uses an `<input type=file>` (with
/// `multiple` and `webkitdirectory`). "Show in Explorer" (`reveal`) stays
/// `Unsupported`, and the paths returned by the web are just names: the
/// browser hands out file handles, not disk paths.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserDialogs;

impl iron_platform::NativeDialogs for BrowserDialogs {
    fn dialogs_platform(&self) -> &'static str {
        "web"
    }

    fn open_file(
        &self,
        _request: &iron_platform::FileDialogRequest,
    ) -> PlatformResult<Option<std::path::PathBuf>> {
        Err(PlatformError::unsupported(
            "open file dialog",
            crate::PLATFORM_NAME,
        ))
    }

    fn save_file(
        &self,
        _request: &iron_platform::FileDialogRequest,
    ) -> PlatformResult<Option<std::path::PathBuf>> {
        Err(PlatformError::unsupported(
            "save file dialog",
            crate::PLATFORM_NAME,
        ))
    }

    fn message(
        &self,
        _request: &iron_platform::MessageRequest,
    ) -> PlatformResult<iron_platform::MessageResponse> {
        Err(PlatformError::unsupported(
            "message dialog",
            crate::PLATFORM_NAME,
        ))
    }

    fn download_text(&self, file_name: &str, mime: &str, contents: &str) -> PlatformResult<()> {
        let parts = js_sys::Array::of1(&JsValue::from_str(contents));
        let options = web_sys::BlobPropertyBag::new();
        options.set_type(mime);
        let blob = web_sys::Blob::new_with_str_sequence_and_options(&parts, &options)
            .map_err(|e| js_error("Blob", &e))?;
        download_blob(&blob, file_name)
    }

    fn download_bytes(&self, file_name: &str, mime: &str, bytes: &[u8]) -> PlatformResult<()> {
        let array = js_sys::Uint8Array::from(bytes);
        let parts = js_sys::Array::of1(&array);
        let options = web_sys::BlobPropertyBag::new();
        options.set_type(mime);
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options)
            .map_err(|e| js_error("Blob", &e))?;
        download_blob(&blob, file_name)
    }

    fn pick_is_nonblocking(&self) -> bool {
        true
    }

    fn pick_async(
        &self,
        request: iron_platform::PickRequest,
        on_done: iron_platform::PickCallback,
    ) {
        // The callback waits in a slot shared by the `change` and `cancel`
        // listeners; whichever fires first takes it, so it runs exactly once.
        let slot: PickSlot = Rc::new(RefCell::new(Some(on_done)));
        if let Err(error) = start_browser_pick(&request, &slot) {
            deliver_pick(&slot, Err(error));
        }
    }
}

type PickSlot = Rc<RefCell<Option<iron_platform::PickCallback>>>;

fn deliver_pick(slot: &PickSlot, result: PlatformResult<Vec<PathBuf>>) {
    let done = slot.borrow_mut().take();
    if let Some(done) = done {
        done(result);
    }
}

// Listener closures still alive, counted in test builds only.
#[cfg(test)]
iron_thread_store::thread_store! {
    static LIVE_LISTENERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Stands for one listener closure: it counts itself while it lives, so a
/// test can see the closures that a delivered pick still holds. It exists in
/// test builds only.
#[cfg(test)]
struct ListenerLife;

#[cfg(test)]
impl ListenerLife {
    fn new() -> Self {
        LIVE_LISTENERS.with(|live| live.set(live.get() + 1));
        Self
    }
}

#[cfg(test)]
impl Drop for ListenerLife {
    fn drop(&mut self) {
        LIVE_LISTENERS.with(|live| live.set(live.get() - 1));
    }
}

/// Creates a detached `<input type=file>`, listens to `change` and `cancel`
/// and clicks it (the caller is inside a user gesture, as the browser needs).
/// Returns the input.
fn start_browser_pick(
    request: &iron_platform::PickRequest,
    slot: &PickSlot,
) -> PlatformResult<web_sys::HtmlInputElement> {
    let folders = request.target == iron_platform::PickTarget::Folders;
    let document = window()?
        .document()
        .ok_or_else(|| PlatformError::Failed("no document".into()))?;
    let input = document
        .create_element("input")
        .map_err(|e| js_error("createElement", &e))?
        .dyn_into::<web_sys::HtmlInputElement>()
        .map_err(|_| PlatformError::Failed("input cast".into()))?;
    input.set_type("file");
    input.set_multiple(request.multiple);
    if folders {
        input
            .set_attribute("webkitdirectory", "")
            .map_err(|e| js_error("webkitdirectory", &e))?;
    } else if let Some(accept) = accept_attribute(&request.dialog.filters) {
        input.set_accept(&accept);
    }

    // One listener for both events. The first event that fires takes the
    // callback and removes the listener from both, so it runs once. It is a
    // `once` closure: the browser frees it after that call returns, outside
    // the handler, and a delivered pick keeps no closure.
    let listener_slot: Rc<RefCell<Option<Function>>> = Rc::new(RefCell::new(None));
    let listener = {
        let slot = slot.clone();
        let input = input.clone();
        let listener_slot = listener_slot.clone();
        #[cfg(test)]
        let life = ListenerLife::new();
        Closure::once_into_js(move |_: web_sys::Event| {
            #[cfg(test)]
            let _ = &life;
            let listener = listener_slot.borrow_mut().take();
            if let Some(listener) = listener {
                let _ = input.remove_event_listener_with_callback("change", &listener);
                let _ = input.remove_event_listener_with_callback("cancel", &listener);
            }
            // The input decides: a cancel that finds files chosen delivers them
            // (the browser fires `cancel` on a re-selection too), and an empty
            // input delivers nothing.
            deliver_pick(&slot, Ok(selected_paths(&input, folders)));
        })
    };
    let listener: Function = listener.unchecked_into();
    *listener_slot.borrow_mut() = Some(listener.clone());
    for name in ["change", "cancel"] {
        input
            .add_event_listener_with_callback(name, &listener)
            .map_err(|e| js_error("pick listener", &e))?;
    }

    input.click();
    Ok(input)
}

/// The `accept` attribute for the filters: `("JSON", "*.json;*.png")` becomes
/// `.json,.png`. The input has no file-type list, so by the shared rule of
/// [`iron_platform::allowed_extensions`] an "All files" choice (`*` / `*.*`)
/// means no `accept` at all.
fn accept_attribute(filters: &[(String, String)]) -> Option<String> {
    let extensions = iron_platform::allowed_extensions(filters)?;
    let tokens: Vec<String> = extensions.iter().map(|ext| format!(".{ext}")).collect();
    (!tokens.is_empty()).then(|| tokens.join(","))
}

/// Files chosen in the input. Folders: the distinct top-level folder names
/// (first segment of `webkitRelativePath`). Files: their names.
fn selected_paths(input: &web_sys::HtmlInputElement, folders: bool) -> Vec<PathBuf> {
    let Some(files) = input.files() else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    for index in 0..files.length() {
        let Some(file) = files.get(index) else {
            continue;
        };
        // Not in web-sys 0.3.106's `File` bindings; read the property directly.
        let relative = Reflect::get(&file, &JsValue::from_str("webkitRelativePath"))
            .ok()
            .and_then(|value| value.as_string())
            .unwrap_or_default();
        let path = if relative.is_empty() {
            PathBuf::from(file.name())
        } else {
            let top = relative.split('/').next().unwrap_or_default();
            PathBuf::from(top)
        };
        if !folders || !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// Clicks a hidden anchor at an object URL of `blob`, named `file_name`.
fn download_blob(blob: &web_sys::Blob, file_name: &str) -> PlatformResult<()> {
    let url = web_sys::Url::create_object_url_with_blob(blob)
        .map_err(|e| js_error("URL.createObjectURL", &e))?;
    let document = window()?
        .document()
        .ok_or_else(|| PlatformError::Failed("no document".into()))?;
    let anchor = document
        .create_element("a")
        .map_err(|e| js_error("createElement", &e))?
        .dyn_into::<web_sys::HtmlAnchorElement>()
        .map_err(|_| PlatformError::Failed("anchor cast".into()))?;
    anchor.set_href(&url);
    anchor.set_download(file_name);
    anchor.click();
    let _ = web_sys::Url::revoke_object_url(&url);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use wasm_bindgen::JsValue;
    use web_sys::{DataTransfer, Event, File, HtmlInputElement};

    /// Each delivery of a pick, in order: `None` for an error.
    type Deliveries = Arc<Mutex<Vec<Option<Vec<PathBuf>>>>>;

    /// `false` on Node, which has no DOM: the test needs the browser
    /// (`WASM_BINDGEN_USE_BROWSER=1`) and is skipped elsewhere.
    fn browser() -> bool {
        web_sys::window().is_some()
    }

    fn live_listeners() -> usize {
        LIVE_LISTENERS.with(std::cell::Cell::get)
    }

    fn request() -> iron_platform::PickRequest {
        iron_platform::PickRequest {
            dialog: iron_platform::FileDialogRequest::default(),
            target: iron_platform::PickTarget::Files,
            multiple: true,
        }
    }

    /// Starts a pick whose deliveries are recorded in `deliveries`.
    fn start(deliveries: &Deliveries) -> Option<HtmlInputElement> {
        let sink = deliveries.clone();
        let done: iron_platform::PickCallback =
            Box::new(move |result: PlatformResult<Vec<PathBuf>>| {
                if let Ok(mut all) = sink.lock() {
                    all.push(result.ok());
                }
            });
        let slot: PickSlot = Rc::new(RefCell::new(Some(done)));
        start_browser_pick(&request(), &slot).ok()
    }

    /// Dispatches `name` (`change` or `cancel`) on the input.
    fn fire(input: &HtmlInputElement, name: &str) {
        if let Ok(event) = Event::new(name) {
            let _ = input.dispatch_event(&event);
        }
    }

    /// Puts one file named `name` in the input, as the user's choice would.
    fn choose(input: &HtmlInputElement, name: &str) -> bool {
        let parts: JsValue = js_sys::Array::of1(&JsValue::from_str("x")).into();
        let Ok(file) = File::new_with_str_sequence(&parts, name) else {
            return false;
        };
        let Ok(transfer) = DataTransfer::new() else {
            return false;
        };
        let Ok(items) = Reflect::get(&transfer, &JsValue::from_str("items")) else {
            return false;
        };
        let Ok(add) = Reflect::get(&items, &JsValue::from_str("add"))
            .and_then(|add| add.dyn_into::<Function>())
        else {
            return false;
        };
        if add.call1(&items, &file).is_err() {
            return false;
        }
        input.set_files(transfer.files().as_ref());
        true
    }

    fn delivered(deliveries: &Deliveries) -> usize {
        deliveries.lock().map_or(0, |all| all.len())
    }

    /// Each delivered pick releases its listener closures, so
    /// repeated picks leave none behind.
    #[test]
    fn a_delivered_pick_releases_its_listener_closures() {
        if !browser() {
            wasm_bindgen_test::console_log!("SKIPPED (no browser): the test needs a page");
            return;
        }
        let deliveries: Deliveries = Arc::new(Mutex::new(Vec::new()));
        let before = live_listeners();
        for _ in 0..20 {
            let input = start(&deliveries);
            assert!(input.is_some(), "the browser creates the file input");
            if let Some(input) = input {
                fire(&input, "cancel");
            }
        }
        assert_eq!(delivered(&deliveries), 20, "each pick is delivered once");
        assert_eq!(
            live_listeners(),
            before,
            "delivered picks hold no listener closure"
        );
    }

    /// A cancel that finds files in the input delivers them (the
    /// browser fires `cancel` on a re-selection too), not an empty pick.
    #[test]
    fn a_cancel_with_files_in_the_input_delivers_them() {
        if !browser() {
            wasm_bindgen_test::console_log!("SKIPPED (no browser): the test needs a page");
            return;
        }
        let deliveries: Deliveries = Arc::new(Mutex::new(Vec::new()));
        let input = start(&deliveries);
        assert!(input.is_some(), "the browser creates the file input");
        if let Some(input) = input {
            assert!(choose(&input, "a.txt"), "the test puts a file in the input");
            fire(&input, "cancel");
        }
        let got = deliveries.lock().map(|all| all.clone()).unwrap_or_default();
        assert_eq!(got, vec![Some(vec![PathBuf::from("a.txt")])]);
    }

    /// A change and a later cancel deliver once: the second one finds nothing.
    #[test]
    fn a_change_then_a_cancel_deliver_only_once() {
        if !browser() {
            wasm_bindgen_test::console_log!("SKIPPED (no browser): the test needs a page");
            return;
        }
        let deliveries: Deliveries = Arc::new(Mutex::new(Vec::new()));
        let input = start(&deliveries);
        assert!(input.is_some(), "the browser creates the file input");
        if let Some(input) = input {
            assert!(choose(&input, "a.txt"), "the test puts a file in the input");
            fire(&input, "change");
            fire(&input, "cancel");
        }
        let got = deliveries.lock().map(|all| all.clone()).unwrap_or_default();
        assert_eq!(got, vec![Some(vec![PathBuf::from("a.txt")])]);
    }
}
