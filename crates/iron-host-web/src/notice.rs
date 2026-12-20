//! What the page says when the app cannot go on.
//!
//! Three things stop a web app without a word: a browser with no WebGPU, a
//! GPU that cannot be started or recovered, and a panic (the wasm module is
//! gone after it). The page used to keep a blank canvas or the last frame,
//! with only a line in the console. Now the host shows a discreet banner with
//! a "Reload" button (the texts come from the localized [`UiStrings`] table)
//! and logs the same sentence to the console.
//!
//! The app can take the notice over with [`set_notice_handler`]: the handler
//! receives a [`Notice`] with the localized texts and draws its own; the
//! default banner is then not shown. A notice is shown once per kind.
//!
//! The page itself can take it over too, with no Rust: each notice without a
//! handler is first a cancelable `iron:notice` event on `window`, whose
//! `detail` is `{kind, message, reloadLabel, detail}`. `preventDefault()`
//! keeps the default banner away. A page that shows its own loading screen
//! uses it to end the wait at once when the GPU fails.
//!
//! Nothing here runs at rest: it only runs when a failure is reported.
use iron_engine_core::locale::{Locale, UiStrings};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

/// Id of the default banner element on the page.
const BANNER_ID: &str = "iron-notice";

/// Why the page is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    /// The browser has no WebGPU (or no adapter for it).
    NoWebGpu,
    /// The GPU could not be started or recovered.
    GpuFailed,
    /// A panic stopped the app.
    Panic,
}

impl NoticeKind {
    /// The name in the `iron:notice` event: `no-webgpu`, `gpu-failed` or
    /// `panic`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::NoWebGpu => "no-webgpu",
            Self::GpuFailed => "gpu-failed",
            Self::Panic => "panic",
        }
    }
}

/// A notice for the page, with the texts in the page's language.
#[derive(Debug, Clone)]
pub struct Notice {
    /// What happened.
    pub kind: NoticeKind,
    /// The sentence for the user.
    pub message: String,
    /// The label of the "reload the page" action.
    pub reload_label: String,
    /// The technical detail (for the console or a bug report).
    pub detail: String,
}

impl Notice {
    /// Reloads the page: what the "Reload" action of a custom notice calls.
    pub fn reload() {
        if let Some(window) = web_sys::window() {
            let _ = window.location().reload();
        }
    }
}

type Handler = Rc<dyn Fn(&Notice)>;

iron_thread_store::thread_store! {
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
    static SHOWN: Cell<Option<NoticeKind>> = const { Cell::new(None) };
}

/// Replaces the default banner with the app's own notice. The handler is
/// called once per kind of failure; [`Notice::reload`] reloads the page.
pub fn set_notice_handler(handler: impl Fn(&Notice) + 'static) {
    HANDLER.with(|slot| *slot.borrow_mut() = Some(Rc::new(handler)));
}

/// Tells the page that the app cannot go on, once per kind. Called by the
/// host; an app may call it for a failure of its own.
pub fn show_notice(kind: NoticeKind, detail: &str) {
    if SHOWN.with(|shown| shown.replace(Some(kind))) == Some(kind) {
        return;
    }
    let notice = build(kind, detail);
    if kind != NoticeKind::Panic {
        // The panic hook already printed the panic itself.
        web_sys::console::error_1(&JsValue::from_str(&format!(
            "[iron] {} ({})",
            notice.message, notice.detail
        )));
    }
    // A handler that panics must not find its own slot borrowed.
    let handler = HANDLER.with(|slot| slot.try_borrow().ok().and_then(|slot| slot.clone()));
    match handler {
        Some(handler) => handler(&notice),
        None if page_takes(&notice) => {}
        None => default_banner(&notice),
    }
}

/// Offers the notice to the page as a cancelable `iron:notice` event on
/// `window`. `true` when a listener called `preventDefault()`.
fn page_takes(notice: &Notice) -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let detail = js_sys::Object::new();
    for (key, value) in [
        ("kind", notice.kind.name()),
        ("message", &notice.message),
        ("reloadLabel", &notice.reload_label),
        ("detail", &notice.detail),
    ] {
        let _ = js_sys::Reflect::set(&detail, &key.into(), &value.into());
    }
    let init = web_sys::CustomEventInit::new();
    init.set_cancelable(true);
    init.set_detail(&detail);
    web_sys::CustomEvent::new_with_event_init_dict("iron:notice", &init)
        .and_then(|event| window.dispatch_event(&event))
        .is_ok_and(|shown| !shown)
}

/// The page lacks WebGPU: say so before the app even tries (the host would
/// only find out after its retries).
pub(crate) fn check_webgpu() {
    if !has_webgpu() {
        show_notice(NoticeKind::NoWebGpu, "navigator.gpu is not available");
    }
}

/// What the host tells the page when its GPU recovery gives up: the missing
/// WebGPU, or a GPU that failed for good.
pub(crate) fn gpu_failure_observer() -> Box<dyn FnMut(&str)> {
    Box::new(|detail| {
        let kind = if has_webgpu() {
            NoticeKind::GpuFailed
        } else {
            NoticeKind::NoWebGpu
        };
        show_notice(kind, detail);
    })
}

/// The panic hook calls this after printing to the console.
pub(crate) fn on_panic(info: &str) {
    show_notice(NoticeKind::Panic, info);
}

fn navigator() -> Option<JsValue> {
    js_sys::Reflect::get(&js_sys::global(), &"navigator".into())
        .ok()
        .filter(|navigator| !navigator.is_undefined() && !navigator.is_null())
}

fn has_webgpu() -> bool {
    navigator()
        .and_then(|navigator| js_sys::Reflect::get(&navigator, &"gpu".into()).ok())
        .is_some_and(|gpu| !gpu.is_undefined() && !gpu.is_null())
}

/// The page's language from `navigator.languages`; English when none is in
/// the locale table (an unknown language is likelier to read it).
fn page_locale() -> Locale {
    let Some(navigator) = navigator() else {
        return Locale::EnUs;
    };
    let mut tags: Vec<String> = Vec::new();
    if let Ok(list) = js_sys::Reflect::get(&navigator, &"languages".into()) {
        tags.extend(
            js_sys::Array::from(&list)
                .iter()
                .filter_map(|tag| tag.as_string()),
        );
    }
    if let Some(tag) = js_sys::Reflect::get(&navigator, &"language".into())
        .ok()
        .and_then(|tag| tag.as_string())
    {
        tags.push(tag);
    }
    Locale::negotiate(tags.iter().map(String::as_str), Locale::EnUs)
}

fn build(kind: NoticeKind, detail: &str) -> Notice {
    let strings = UiStrings::of(page_locale());
    let message = match kind {
        NoticeKind::NoWebGpu => strings.web_no_webgpu,
        NoticeKind::GpuFailed => strings.web_gpu_failed,
        NoticeKind::Panic => strings.web_panic,
    };
    Notice {
        kind,
        message: message.to_owned(),
        reload_label: strings.web_notice_reload.to_owned(),
        detail: detail.to_owned(),
    }
}

/// The default banner: a bar at the bottom of the page with the sentence and
/// a "Reload" button. A later notice rewrites the sentence of the same bar.
fn default_banner(notice: &Notice) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    if let Some(existing) = document.get_element_by_id(BANNER_ID) {
        if let Ok(Some(text)) = existing.query_selector("span") {
            text.set_text_content(Some(&notice.message));
        }
        return;
    }
    let Some(parent) = document
        .body()
        .map(|body| body.unchecked_into::<web_sys::Node>())
    else {
        return;
    };
    let (Ok(bar), Ok(text), Ok(button)) = (
        document.create_element("div"),
        document.create_element("span"),
        document.create_element("button"),
    ) else {
        return;
    };
    let _ = bar.set_attribute("id", BANNER_ID);
    let _ = bar.set_attribute("role", "alert");
    let _ = bar.set_attribute(
        "style",
        "position:fixed;left:0;right:0;bottom:0;z-index:2147483647;display:flex;\
         flex-wrap:wrap;gap:12px;align-items:center;justify-content:center;\
         padding:10px 16px;background:#1f1f23;color:#f2f2f5;\
         font:14px/1.4 system-ui,sans-serif;box-shadow:0 -1px 6px rgba(0,0,0,.35)",
    );
    text.set_text_content(Some(&notice.message));
    button.set_text_content(Some(&notice.reload_label));
    let _ = button.set_attribute(
        "style",
        "font:inherit;color:inherit;background:transparent;border:1px solid currentColor;\
         border-radius:6px;padding:4px 12px;cursor:pointer",
    );
    // One closure per notice, created here, never per frame.
    let on_click = Closure::<dyn FnMut()>::new(Notice::reload);
    let _ = button.add_event_listener_with_callback("click", on_click.as_ref().unchecked_ref());
    on_click.forget();
    let _ = bar.append_child(&text);
    let _ = bar.append_child(&button);
    let _ = parent.append_child(&bar);
}
