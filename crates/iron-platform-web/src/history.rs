//! [`BrowserHistory`] over the History API: `pushState`,
//! `replaceState`, `go`, `history.state`, the `popstate` event,
//! `document.title`, `performance.timeOrigin` (one per page load) and
//! `window.open(address, "_blank", "noopener")` and
//! `location.assign(address)`.
//!
//! The state stored with each entry is the text the caller gives (a
//! string in `history.state`). Nothing runs until something changes: the
//! only listener is the `popstate` one of each subscription.
use iron_platform::browser_history::{
    validate_history_address, validate_leave_address, BrowserHistory, HistoryPop,
    HistorySubscription, PopListener,
};
use iron_platform::{PlatformError, PlatformResult};
use std::cell::RefCell;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Event, PopStateEvent, Window};

fn window() -> PlatformResult<Window> {
    web_sys::window().ok_or_else(|| PlatformError::Failed("no window object".into()))
}

fn failed(what: &str, error: &JsValue) -> PlatformError {
    let detail = error
        .as_string()
        .or_else(|| {
            js_sys::Reflect::get(error, &JsValue::from_str("message"))
                .ok()
                .and_then(|m| m.as_string())
        })
        .unwrap_or_else(|| "unknown error".into());
    PlatformError::Failed(format!("{what}: {detail}"))
}

fn location_of(window: &Window) -> String {
    let location = window.location();
    let mut address = location.pathname().unwrap_or_default();
    address.push_str(&location.search().unwrap_or_default());
    address.push_str(&location.hash().unwrap_or_default());
    address
}

/// The page's session history.
#[derive(Debug, Clone, Copy, Default)]
pub struct WebBrowserHistory;

impl WebBrowserHistory {
    /// The history of the current page.
    pub fn new() -> Self {
        Self
    }

    fn write(&self, address: &str, state: &str, push: bool) -> PlatformResult<()> {
        validate_history_address(address)?;
        let history = window()?.history().map_err(|e| failed("history", &e))?;
        let state = JsValue::from_str(state);
        let result = if push {
            history.push_state_with_url(&state, "", Some(address))
        } else {
            history.replace_state_with_url(&state, "", Some(address))
        };
        result.map_err(|e| failed(if push { "pushState" } else { "replaceState" }, &e))
    }
}

impl BrowserHistory for WebBrowserHistory {
    fn history_platform(&self) -> &'static str {
        "web"
    }

    fn is_supported(&self) -> bool {
        web_sys::window().is_some_and(|w| w.history().is_ok())
    }

    fn location(&self) -> String {
        web_sys::window()
            .map(|w| location_of(&w))
            .unwrap_or_default()
    }

    fn state(&self) -> Option<String> {
        web_sys::window()?.history().ok()?.state().ok()?.as_string()
    }

    fn push(&self, address: &str, state: &str) -> PlatformResult<()> {
        self.write(address, state, true)
    }

    fn replace(&self, address: &str, state: &str) -> PlatformResult<()> {
        self.write(address, state, false)
    }

    fn go(&self, delta: i32) -> PlatformResult<()> {
        window()?
            .history()
            .map_err(|e| failed("history", &e))?
            .go_with_delta(delta)
            .map_err(|e| failed("history.go", &e))
    }

    fn title(&self) -> String {
        web_sys::window()
            .and_then(|w| w.document())
            .map(|d| d.title())
            .unwrap_or_default()
    }

    fn set_title(&self, title: &str) {
        if let Some(document) = web_sys::window().and_then(|w| w.document()) {
            if document.title() != title {
                document.set_title(title);
            }
        }
    }

    fn document_id(&self) -> u64 {
        // Microseconds of the page's time origin: a new value per load.
        web_sys::window()
            .and_then(|w| w.performance())
            .map(|p| (p.time_origin() * 1000.0) as u64)
            .unwrap_or(0)
    }

    fn subscribe(&self, listener: PopListener) -> PlatformResult<HistorySubscription> {
        let window = window()?;
        let listener = RefCell::new(listener);
        let closure = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
            let state = event
                .dyn_ref::<PopStateEvent>()
                .and_then(|e| e.state().as_string());
            let location = web_sys::window()
                .map(|w| location_of(&w))
                .unwrap_or_default();
            if let Ok(mut listener) = listener.try_borrow_mut() {
                listener(&HistoryPop { location, state });
            }
        });
        window
            .add_event_listener_with_callback("popstate", closure.as_ref().unchecked_ref())
            .map_err(|e| failed("popstate", &e))?;
        Ok(HistorySubscription::new(move || {
            if let Some(window) = web_sys::window() {
                let _ = window.remove_event_listener_with_callback(
                    "popstate",
                    closure.as_ref().unchecked_ref(),
                );
            }
            drop(closure);
        }))
    }

    fn open_in_new_tab(&self, address: &str) -> PlatformResult<()> {
        validate_leave_address(address)?;
        // With `noopener` the browser answers `null` even when it opened.
        window()?
            .open_with_url_and_target_and_features(address, "_blank", "noopener")
            .map(|_| ())
            .map_err(|e| failed("window.open", &e))
    }

    /// `location.assign`, after [`validate_leave_address`].
    fn assign(&self, address: &str) -> PlatformResult<()> {
        validate_leave_address(address)?;
        window()?
            .location()
            .assign(address)
            .map_err(|e| failed("location.assign", &e))
    }
}
