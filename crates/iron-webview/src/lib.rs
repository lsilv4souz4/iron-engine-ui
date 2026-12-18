//! # iron-webview
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-webview-core` (shared web view contracts), `iron-security` (the policy of a
//! security profile, optional: feature `security`), `iron-engine-core`
//! (widget tree and layout), `iron-components` (fallback text widget), `iron-webview-windows` (WebView2 backend, on
//! Windows), `iron-webview-web` (iframe backend, on wasm32),
//! `iron-webview-linux` (WebKitGTK backend, on Linux), `iron-webview-macos`
//! (WKWebView backend, on macOS).
//!
//! Web page inside an Iron Engine UI app, in two modes:
//!
//! 1. **Own window** ([`WebView::open_window`]): an OS window with only the page.
//! 2. **Embedded** ([`Md3WebView`]): the page takes the rectangle of a widget.
//!    On the desktop it is a native child window that the host moves, clips,
//!    shows and hides after every frame ([`after_frame`]); on the web host it
//!    is an `<iframe>` laid over the canvas.
//!
//! Backends live in one crate per platform, and each build compiles only its
//! own: `iron-webview-windows` (WebView2), `iron-webview-web` (`<iframe>`),
//! `iron-webview-linux` (WebKitGTK 6) and `iron-webview-macos` (WKWebView).
//! The shared contract (policy, URL, events, [`Backend`]) is
//! `iron-webview-core`.
//!
//! The common API is the [`WebView`] handle: navigate, back/forward, reload,
//! observable title/URL/loading ([`Signal`]s), events, an optional JS↔Rust
//! message bridge and a [`WebViewPolicy`] checked before every navigation,
//! permission, download, pop-up and message.
//!
//! Zero idle work: nothing runs between frames. Backend callbacks queue events
//! and post one job to the UI thread, which applies them and asks for a redraw.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

pub use iron_webview_core::{policy, url};
mod widget;

mod backend;

pub use iron_webview_core::{
    BlockReason, NavigationDecision, PermissionKind, PhysicalRect, Placement, WebViewError,
    WebViewEvent, WebViewPolicy, STRICT_CSP,
};
pub use widget::Md3WebView;

use iron_engine_core::core::graph::Signal;
use iron_webview_core::{Backend, Sink, SinkTarget};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Detached,
    Embedded,
    Window,
}

/// Paint-time record of the embedded widget for the next [`after_frame`].
#[derive(Debug, Clone, Copy, Default)]
struct EmbedSlot {
    /// Logical layout rectangle and clip at the last paint.
    rect: [f32; 4],
    clip: [f32; 4],
    /// Painted since the last `after_frame` (cleared there).
    painted: bool,
    /// The widget was dropped.
    detached: bool,
}

/// Event listener registered with [`WebView::on_event`].
type Listener = Rc<dyn Fn(&WebView, &WebViewEvent)>;
/// [`WebView::intercept_navigation`].
type Interceptor = Rc<dyn Fn(&str) -> bool>;

pub(crate) struct Shared {
    policy: RefCell<WebViewPolicy>,
    queue: RefCell<VecDeque<WebViewEvent>>,
    listeners: RefCell<Vec<Listener>>,
    interceptor: RefCell<Option<Interceptor>>,
    backend: RefCell<Option<Box<dyn Backend>>>,
    /// URL (or HTML) to load once the backend exists.
    initial: RefCell<Option<Initial>>,
    mode: Cell<Mode>,
    embed: Cell<EmbedSlot>,
    shown: Cell<bool>,
    last_placement: Cell<Option<Placement>>,
    title: Signal<String>,
    url: Signal<String>,
    loading: Signal<bool>,
    error: Signal<Option<String>>,
    can_back: Cell<bool>,
    can_forward: Cell<bool>,
    window_title: RefCell<String>,
}

#[derive(Debug, Clone)]
enum Initial {
    Url(String),
    Html(String),
}

/// Handle of one WebView. Cloning shares it; the engine closes when the last
/// handle and the widget are dropped (or on [`close`](Self::close)).
#[derive(Clone)]
pub struct WebView(Rc<Shared>);

impl std::fmt::Debug for WebView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebView")
            .field("url", &self.0.url.get())
            .field("title", &self.0.title.get())
            .field("mode", &self.0.mode.get())
            .finish_non_exhaustive()
    }
}

impl Default for WebView {
    fn default() -> Self {
        Self::new(WebViewPolicy::default())
    }
}

iron_thread_store::thread_store! {
    static REGISTRY: RefCell<Vec<Weak<Shared>>> = const { RefCell::new(Vec::new()) };
    static PUMP_POSTED: Cell<bool> = const { Cell::new(false) };
}

impl WebView {
    /// WebView with `policy`. No engine starts until it is shown (embedded)
    /// or [`open_window`](Self::open_window) is called.
    pub fn new(policy: WebViewPolicy) -> Self {
        let shared = Rc::new(Shared {
            policy: RefCell::new(policy),
            queue: RefCell::new(VecDeque::new()),
            listeners: RefCell::new(Vec::new()),
            interceptor: RefCell::new(None),
            backend: RefCell::new(None),
            initial: RefCell::new(None),
            mode: Cell::new(Mode::Detached),
            embed: Cell::new(EmbedSlot::default()),
            shown: Cell::new(false),
            last_placement: Cell::new(None),
            title: Signal::new(String::new()),
            url: Signal::new(String::new()),
            loading: Signal::new(false),
            error: Signal::new(None),
            can_back: Cell::new(false),
            can_forward: Cell::new(false),
            window_title: RefCell::new("Iron WebView".to_owned()),
        });
        REGISTRY.with(|r| {
            let mut r = r.borrow_mut();
            r.retain(|w| w.strong_count() > 0);
            r.push(Rc::downgrade(&shared));
        });
        Self(shared)
    }

    /// Sets the first page (before the engine starts) or navigates.
    pub fn with_url(self, url: impl Into<String>) -> Self {
        self.navigate(&url.into());
        self
    }

    /// Title of the own window (mode 1).
    pub fn with_window_title(self, title: impl Into<String>) -> Self {
        *self.0.window_title.borrow_mut() = title.into();
        self
    }

    /// Calls `listener` for every event, on the UI thread.
    pub fn on_event(&self, listener: impl Fn(&WebView, &WebViewEvent) + 'static) {
        self.0.listeners.borrow_mut().push(Rc::new(listener));
    }

    /// Asks `take` about every navigation, before the policy: the
    /// app answers `true` for a link it opens itself (one of its own
    /// screens, see `iron-router`). Such a navigation never loads in the
    /// page; it is reported as [`WebViewEvent::NavigationBlocked`] with
    /// [`BlockReason::AppLink`]. Backends that decide through the sink
    /// (WebView2) ask it for links the page follows too; the Linux and
    /// macOS backends keep their own copy of the policy and only see it for
    /// [`navigate`](Self::navigate). Replaces an earlier one.
    pub fn intercept_navigation(&self, take: impl Fn(&str) -> bool + 'static) {
        *self.0.interceptor.borrow_mut() = Some(Rc::new(take));
    }

    /// Current policy.
    pub fn policy(&self) -> WebViewPolicy {
        self.0.policy.borrow().clone()
    }

    /// Replaces the policy. Navigation rules, permissions, downloads, popups,
    /// the bridge and developer tools follow the new policy at once (the
    /// engine applies the settings that can change at run time). The CSP,
    /// the storage profile and `ephemeral` are read only when the WebView is
    /// created: a new WebView is needed to change them.
    pub fn set_policy(&self, policy: WebViewPolicy) {
        *self.0.policy.borrow_mut() = policy;
        let policy = self.policy();
        if let Some(backend) = self.0.backend.borrow_mut().as_mut() {
            backend.apply_policy(&policy);
        }
    }

    /// Navigates to `url` after checking the policy. A refused URL produces
    /// [`WebViewEvent::NavigationBlocked`] (or `ExternalLinkRequested`).
    pub fn navigate(&self, url: &str) {
        let decision = decide(&self.0, url);
        match decision {
            NavigationDecision::Allow => {}
            NavigationDecision::Block(reason) => {
                self.sink().emit(WebViewEvent::NavigationBlocked {
                    url: url.to_owned(),
                    reason,
                });
                return;
            }
            NavigationDecision::OpenExternal => {
                self.sink().emit(WebViewEvent::ExternalLinkRequested {
                    url: url.to_owned(),
                });
                return;
            }
        }
        match self.0.backend.borrow_mut().as_mut() {
            Some(backend) => backend.navigate(url),
            None => *self.0.initial.borrow_mut() = Some(Initial::Url(url.to_owned())),
        }
    }

    /// Shows HTML produced by the app (not subject to the origin policy, but
    /// still to CSP, permissions and the bridge rules: its origin is opaque).
    pub fn navigate_to_string(&self, html: &str) {
        match self.0.backend.borrow_mut().as_mut() {
            Some(backend) => backend.navigate_to_string(html),
            None => *self.0.initial.borrow_mut() = Some(Initial::Html(html.to_owned())),
        }
    }

    /// Navigates back in history, if the engine is running.
    pub fn go_back(&self) {
        if let Some(b) = self.0.backend.borrow_mut().as_mut() {
            b.go_back();
        }
    }

    /// Navigates forward in history, if the engine is running.
    pub fn go_forward(&self) {
        if let Some(b) = self.0.backend.borrow_mut().as_mut() {
            b.go_forward();
        }
    }

    /// Reloads the current page.
    pub fn reload(&self) {
        if let Some(b) = self.0.backend.borrow_mut().as_mut() {
            b.reload();
        }
    }

    /// Stops the current navigation.
    pub fn stop(&self) {
        if let Some(b) = self.0.backend.borrow_mut().as_mut() {
            b.stop();
        }
    }

    /// Sends a JSON text to the page (`window.chrome.webview` message on
    /// WebView2, `postMessage` on the web). Dropped unless the current page's
    /// origin is in the bridge list. The page's URL is the one from the last
    /// navigation signal, which can lag the engine by a short moment; the
    /// Windows backend does not check the origin again before posting.
    pub fn post_message(&self, json: &str) -> bool {
        let url = self.0.url.get();
        if !self.0.policy.borrow().bridge_allowed(&url) {
            return false;
        }
        match self.0.backend.borrow_mut().as_mut() {
            Some(b) => {
                b.post_message(json);
                true
            }
            None => false,
        }
    }

    /// Opens the page in its own OS window (mode 1).
    pub fn open_window(&self, width: u32, height: u32) -> Result<(), WebViewError> {
        if self.0.backend.borrow().is_some() {
            return Ok(());
        }
        let title = self.0.window_title.borrow().clone();
        let policy = self.policy();
        let backend = backend::create_window(self.sink(), &policy, &title, width, height)?;
        self.0.mode.set(Mode::Window);
        self.install(backend);
        Ok(())
    }

    /// Closes the engine (and the own window). The handle can start again.
    pub fn close(&self) {
        let backend = self.0.backend.borrow_mut().take();
        if let Some(mut backend) = backend {
            backend.close();
        }
        self.0.shown.set(false);
        self.0.last_placement.set(None);
        self.0.mode.set(Mode::Detached);
    }

    /// The engine is running.
    pub fn is_started(&self) -> bool {
        self.0.backend.borrow().is_some()
    }

    /// Title of the page (signal: widgets can bind to it).
    pub fn title(&self) -> Signal<String> {
        self.0.title
    }

    /// Current URL (signal).
    pub fn url(&self) -> Signal<String> {
        self.0.url
    }

    /// A navigation is in progress (signal).
    pub fn loading(&self) -> Signal<bool> {
        self.0.loading
    }

    /// Last start/engine error, already as text for the user (signal).
    pub fn error(&self) -> Signal<Option<String>> {
        self.0.error
    }

    /// Whether back navigation is currently possible.
    pub fn can_go_back(&self) -> bool {
        self.0.can_back.get()
    }

    /// Whether forward navigation is currently possible.
    pub fn can_go_forward(&self) -> bool {
        self.0.can_forward.get()
    }

    /// The embedded page is shown on screen now.
    pub fn is_shown(&self) -> bool {
        self.0.shown.get()
    }

    /// Placement applied after the last frame (embedded mode), in physical pixels.
    pub fn placement(&self) -> Option<Placement> {
        self.0.last_placement.get()
    }

    /// Applies queued events now. The host does it on its own after each
    /// callback; tests without a host call it directly.
    pub fn pump(&self) -> usize {
        pump_shared(&self.0)
    }

    pub(crate) fn sink(&self) -> Sink {
        Sink::new(Rc::new(SharedSink(Rc::downgrade(&self.0))))
    }

    fn install(&self, backend: Box<dyn Backend>) {
        let initial = self.0.initial.borrow_mut().take();
        let mut slot = self.0.backend.borrow_mut();
        let backend = slot.insert(backend);
        match initial {
            Some(Initial::Url(url)) => backend.navigate(&url),
            Some(Initial::Html(html)) => backend.navigate_to_string(&html),
            None => {}
        }
    }

    pub(crate) fn note_paint(&self, rect: [f32; 4], clip: [f32; 4]) {
        let mut slot = self.0.embed.get();
        slot.rect = rect;
        slot.clip = clip;
        slot.painted = true;
        slot.detached = false;
        self.0.embed.set(slot);
        if self.0.mode.get() == Mode::Detached {
            self.0.mode.set(Mode::Embedded);
        }
    }

    pub(crate) fn note_detached(&self) {
        let mut slot = self.0.embed.get();
        slot.detached = true;
        slot.painted = false;
        self.0.embed.set(slot);
        if self.0.mode.get() == Mode::Embedded && self.0.shown.get() {
            if let Some(b) = self.0.backend.borrow_mut().as_mut() {
                b.set_visible(false);
            }
            self.0.shown.set(false);
        }
    }

    /// Embedded mode, after a frame: start the engine if needed, then place
    /// or hide the child window.
    fn sync_embedded(&self, frame: &FrameInfo) {
        let mut slot = self.0.embed.get();
        let painted = slot.painted && !slot.detached;
        slot.painted = false;
        self.0.embed.set(slot);
        let placement = painted
            .then(|| placement_of(slot.rect, slot.clip, frame.scale_factor))
            .flatten();
        let visible = placement.is_some() && !frame.overlay_open;
        if visible && self.0.backend.borrow().is_none() && self.0.error.get().is_none() {
            let policy = self.policy();
            match backend::create_embedded(self.sink(), &policy, frame.parent_window) {
                Ok(backend) => self.install(backend),
                Err(error) => {
                    self.sink().emit(WebViewEvent::Error(error));
                    return;
                }
            }
        }
        let mut guard = self.0.backend.borrow_mut();
        let Some(backend) = guard.as_mut() else {
            return;
        };
        if let Some(placement) = placement {
            if self.0.last_placement.get() != Some(placement) {
                backend.place(placement);
                self.0.last_placement.set(Some(placement));
            }
        }
        if self.0.shown.get() != visible {
            backend.set_visible(visible);
            self.0.shown.set(visible);
        }
    }
}

/// Visible part of `rect` inside `clip`, in physical pixels; `None` when empty.
fn placement_of(rect: [f32; 4], clip: [f32; 4], scale: f64) -> Option<Placement> {
    let values = rect.iter().chain(clip.iter());
    if !scale.is_finite() || scale <= 0.0 || values.clone().any(|v| !v.is_finite()) {
        return None;
    }
    let px = |v: f32| (f64::from(v) * scale).round() as i32;
    let (rx0, ry0) = (px(rect[0]), px(rect[1]));
    let (rx1, ry1) = (px(rect[0] + rect[2]), px(rect[1] + rect[3]));
    let (cx0, cy0) = (px(clip[0]).max(rx0), px(clip[1]).max(ry0));
    let (cx1, cy1) = (
        px(clip[0] + clip[2]).min(rx1),
        px(clip[1] + clip[3]).min(ry1),
    );
    if cx1 <= cx0 || cy1 <= cy0 {
        return None;
    }
    Some(Placement {
        clip: PhysicalRect {
            x: cx0,
            y: cy0,
            width: cx1 - cx0,
            height: cy1 - cy0,
        },
        page: PhysicalRect {
            x: rx0 - cx0,
            y: ry0 - cy0,
            width: rx1 - rx0,
            height: ry1 - ry0,
        },
    })
}

/// The interceptor first, then the policy.
fn decide(shared: &Shared, url: &str) -> NavigationDecision {
    let interceptor = shared.interceptor.borrow().clone();
    if interceptor.is_some_and(|take| take(url)) {
        return NavigationDecision::Block(BlockReason::AppLink);
    }
    shared.policy.borrow().decide_navigation(url)
}

/// The [`WebView`] side of a backend's [`Sink`]. Holds a weak reference, so
/// a backend never keeps its view alive.
struct SharedSink(Weak<Shared>);

impl SinkTarget for SharedSink {
    fn emit(&self, event: WebViewEvent) {
        let Some(shared) = self.0.upgrade() else {
            return;
        };
        shared.queue.borrow_mut().push_back(event);
        schedule_pump();
    }

    fn decide(&self, url: &str) -> NavigationDecision {
        match self.0.upgrade() {
            Some(shared) => decide(&shared, url),
            None => NavigationDecision::Block(BlockReason::NotAllowed),
        }
    }

    fn visit_policy(&self, f: &mut dyn FnMut(&WebViewPolicy)) -> bool {
        match self.0.upgrade() {
            Some(shared) => {
                f(&shared.policy.borrow());
                true
            }
            None => false,
        }
    }
}

/// Posts one job (at most one pending) that applies the queued events.
fn schedule_pump() {
    if PUMP_POSTED.with(Cell::get) {
        return;
    }
    let Some(handle) = iron_engine_core::core::conductor::current_main_handle() else {
        return;
    };
    let posted = handle
        .post(|ctx| {
            PUMP_POSTED.with(|p| p.set(false));
            if pump_all() > 0 {
                ctx.request_redraw();
            }
        })
        .is_ok();
    PUMP_POSTED.with(|p| p.set(posted));
}

/// Applies the queued events of every live WebView of this thread.
pub fn pump_all() -> usize {
    let live: Vec<Rc<Shared>> = REGISTRY.with(|r| {
        let mut r = r.borrow_mut();
        r.retain(|w| w.strong_count() > 0);
        r.iter().filter_map(Weak::upgrade).collect()
    });
    live.iter().map(pump_shared).sum()
}

fn pump_shared(shared: &Rc<Shared>) -> usize {
    let mut count = 0;
    loop {
        let event = shared.queue.borrow_mut().pop_front();
        let Some(event) = event else {
            break;
        };
        count += 1;
        match &event {
            WebViewEvent::NavigationStarted { .. } => shared.loading.set(true),
            WebViewEvent::Loaded { .. } => shared.loading.set(false),
            WebViewEvent::TitleChanged(title) => shared.title.set(title.clone()),
            WebViewEvent::UrlChanged(url) => shared.url.set(url.clone()),
            WebViewEvent::HistoryChanged {
                can_go_back,
                can_go_forward,
            } => {
                shared.can_back.set(*can_go_back);
                shared.can_forward.set(*can_go_forward);
            }
            WebViewEvent::Error(error) => {
                shared.loading.set(false);
                shared.error.set(Some(error.to_string()));
            }
            WebViewEvent::Ready => shared.error.set(None),
            WebViewEvent::Closed => {
                // The OS window is gone: drop the backend without touching it again.
                let backend = shared.backend.borrow_mut().take();
                drop(backend);
                shared.mode.set(Mode::Detached);
            }
            _ => {}
        }
        let listeners: Vec<_> = shared.listeners.borrow().clone();
        let view = WebView(shared.clone());
        for listener in listeners {
            listener(&view, &event);
        }
    }
    count
}

/// What the host knows after a frame of the main window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameInfo {
    /// Native handle of the window that drew the frame (HWND on Windows).
    pub parent_window: Option<isize>,
    /// Physical pixels per logical pixel.
    pub scale_factor: f64,
    /// A menu, dialog or popup is open: native pages are hidden so they do
    /// not cover it (a native child window always draws above the canvas).
    pub overlay_open: bool,
}

/// Call after every frame of the main window: starts, places, clips and
/// hides the embedded pages. Costs nothing without embedded WebViews.
pub fn after_frame(frame: FrameInfo) {
    let live: Vec<Rc<Shared>> = REGISTRY.with(|r| {
        r.borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|s| s.mode.get() == Mode::Embedded)
            .collect()
    });
    for shared in live {
        WebView(shared).sync_embedded(&frame);
    }
}

/// `true` when this build has a WebView engine for the current platform.
pub fn is_supported() -> bool {
    backend::SUPPORTED
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_clips_and_scales() {
        let p = placement_of([10.0, 20.0, 100.0, 50.0], [0.0, 30.0, 500.0, 500.0], 2.0);
        assert_eq!(
            p,
            Some(Placement {
                clip: PhysicalRect {
                    x: 20,
                    y: 60,
                    width: 200,
                    height: 80
                },
                page: PhysicalRect {
                    x: 0,
                    y: -20,
                    width: 200,
                    height: 100
                },
            })
        );
        assert_eq!(
            placement_of([0.0, 0.0, 10.0, 10.0], [20.0, 20.0, 5.0, 5.0], 1.0),
            None
        );
        assert_eq!(placement_of([0.0, 0.0, f32::NAN, 1.0], [0.0; 4], 1.0), None);
        assert_eq!(
            placement_of([0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 1.0, 1.0], 0.0),
            None
        );
    }

    #[test]
    fn blocked_navigation_is_reported_and_not_queued() {
        let view = WebView::default();
        view.navigate("javascript:alert(1)");
        assert_eq!(view.pump(), 1);
        assert!(view.0.initial.borrow().is_none());
        view.navigate("https://example.com");
        assert!(view.0.initial.borrow().is_some());
    }

    #[test]
    fn events_update_signals_and_listeners() {
        let view = WebView::default();
        let seen = Rc::new(Cell::new(0));
        let s = seen.clone();
        view.on_event(move |_, _| s.set(s.get() + 1));
        let sink = view.sink();
        sink.emit(WebViewEvent::NavigationStarted {
            url: "https://a.com".into(),
        });
        sink.emit(WebViewEvent::TitleChanged("A".into()));
        sink.emit(WebViewEvent::UrlChanged("https://a.com/".into()));
        sink.emit(WebViewEvent::HistoryChanged {
            can_go_back: true,
            can_go_forward: false,
        });
        assert!(view.pump() == 4);
        assert_eq!(view.title().get(), "A");
        assert_eq!(view.url().get(), "https://a.com/");
        assert!(view.loading().get());
        assert!(view.can_go_back() && !view.can_go_forward());
        sink.emit(WebViewEvent::Loaded {
            url: "https://a.com/".into(),
            success: true,
        });
        view.pump();
        assert!(!view.loading().get());
        assert_eq!(seen.get(), 5);
    }

    /// A shown page with history takes System Back before the app
    /// leaves the screen; a hidden page or one without history does not.
    #[test]
    fn system_back_walks_the_page_history_first() {
        use iron_engine_core::core::widget::Widget;
        let view = WebView::default();
        let mut widget = crate::widget::Md3WebView::new(view.clone());
        assert!(!widget.dismiss_active_modal(), "no history yet");
        view.sink().emit(WebViewEvent::HistoryChanged {
            can_go_back: true,
            can_go_forward: false,
        });
        view.pump();
        assert!(!widget.dismiss_active_modal(), "hidden: the app decides");
        view.0.shown.set(true);
        assert!(widget.predictive_back(Some(0.5)), "the gesture previews it");
        assert!(
            !widget.predictive_back(None),
            "a cancelled gesture does nothing"
        );
        assert!(
            widget.dismiss_active_modal(),
            "committed: the page goes back"
        );
    }

    /// A navigation the app takes (a link to one of its own
    /// screens) is refused in the page, before the policy, and reported.
    #[test]
    fn intercepted_links_stay_out_of_the_page() {
        let view = WebView::new(WebViewPolicy::allow_only(["https://docs.example.com"]));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let taken = seen.clone();
        view.intercept_navigation(move |url| {
            taken.borrow_mut().push(url.to_owned());
            url.starts_with("app:")
        });
        assert_eq!(
            view.sink().decide("app://cameras/7"),
            NavigationDecision::Block(BlockReason::AppLink)
        );
        assert_eq!(
            view.sink().decide("https://docs.example.com/x"),
            NavigationDecision::Allow
        );
        view.navigate("app://cameras/8");
        assert!(view.0.initial.borrow().is_none(), "nothing loads");
        let events = Rc::new(RefCell::new(Vec::new()));
        let log = events.clone();
        view.on_event(move |_, event| log.borrow_mut().push(event.clone()));
        view.pump();
        assert_eq!(
            *events.borrow(),
            [WebViewEvent::NavigationBlocked {
                url: "app://cameras/8".into(),
                reason: BlockReason::AppLink,
            }]
        );
        assert_eq!(seen.borrow().len(), 3);
        assert_eq!(BlockReason::AppLink.code(), "app-link");
    }

    #[test]
    fn bridge_is_closed_by_default() {
        let view = WebView::default();
        assert!(!view.post_message("{}"));
    }

    #[test]
    fn after_frame_without_embedded_views_is_free() {
        let _view = WebView::default();
        after_frame(FrameInfo {
            parent_window: None,
            scale_factor: 1.0,
            overlay_open: false,
        });
    }
}
