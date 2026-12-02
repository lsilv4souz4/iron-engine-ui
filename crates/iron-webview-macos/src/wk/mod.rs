//! WKWebView backend (macOS). The only module of this crate with `unsafe`.
//!
//! Threading: everything runs on the main thread, which is the UI thread.
//! WebKit delivers delegate calls through the run loop that winit already
//! drives, so no thread or timer is added (zero idle work). Delegates only
//! call [`Sink`] (which queues) and never call back into the `WebView`.
//!
//! View layout: embedded, a flipped container view (clips its subviews) is a
//! subview of the app's content view and the WKWebView is offset inside it,
//! which clips the page to scroll containers. In own-window mode the
//! WKWebView is the content view of an `NSWindow`.
//!
//! Safety conventions for every `unsafe` block below:
//! * Every object is created, used and released on the main thread
//!   (`MainThreadMarker` checked once in [`WkBackend::create`]); the objc2
//!   wrappers keep the reference counts.
//! * Objects passed to delegate methods are live for the duration of the
//!   call (WebKit's contract); nothing borrowed from them outlives the call.
//! * The `parent` NSView comes from the host (`RawWindowHandle::AppKit`)
//!   and is retained here, so it outlives the container added to it.
//! * KVO observers are removed in [`WkBackend::close`] before they are
//!   released; the delegates are detached there too.

use crate::{bridge, geometry};
use iron_webview_core::url::Origin;
use iron_webview_core::{
    Backend, BlockReason, NavigationDecision, PermissionKind, Placement, Sink, WebViewError,
    WebViewEvent, WebViewPolicy,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    define_class, msg_send, sel, AllocAnyThread, ClassType, DefinedClass, MainThreadMarker,
    MainThreadOnly,
};
use objc2_app_kit::{
    NSBackingStoreType, NSResponder, NSView, NSWindow, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_foundation::{
    NSError, NSKeyValueObservingOptions, NSNotification, NSObject,
    NSObjectNSKeyValueObserverRegistration, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
    NSURLRequest, NSURLResponse, NSURL, NSUUID,
};
use objc2_web_kit::{
    WKContentWorld, WKDownload, WKDownloadDelegate, WKMediaCaptureType, WKNavigation,
    WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationResponse,
    WKNavigationResponsePolicy, WKPermissionDecision, WKScriptMessage, WKScriptMessageHandler,
    WKSecurityOrigin, WKUIDelegate, WKUserContentController, WKUserScript,
    WKUserScriptInjectionTime, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
    WKWindowFeatures,
};
use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;

/// What to create.
pub(crate) enum Spec {
    /// Embedded in the widget rectangle; `parent` is the content NSView.
    Embedded { parent: isize },
    /// Own top-level window.
    Window {
        title: String,
        width: u32,
        height: u32,
    },
}

/// Key paths observed on the WKWebView (KVO).
const OBSERVED: [&str; 4] = ["title", "URL", "canGoBack", "canGoForward"];

/// `NSURLErrorCancelled`: a navigation replaced or cancelled by us.
const URL_ERROR_CANCELLED: isize = -999;
/// `WebKitErrorFrameLoadInterruptedByPolicyChange`: our policy said no.
const WEBKIT_ERROR_POLICY_CHANGE: isize = 102;

fn ns(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}

fn url_text(url: Option<Retained<NSURL>>) -> String {
    url.and_then(|u| u.absoluteString())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn current_url(webview: &WKWebView) -> String {
    // SAFETY: live WKWebView on the main thread (module notes).
    url_text(unsafe { webview.URL() })
}

/// `scheme://host[:port]` of a `WKSecurityOrigin`, normalised like the
/// other backends (`"null"` for opaque origins).
fn origin_text(origin: &WKSecurityOrigin) -> String {
    // SAFETY: `origin` is live for the delegate call (module notes).
    let (scheme, host, port) = unsafe {
        (
            origin.protocol().to_string(),
            origin.host().to_string(),
            origin.port(),
        )
    };
    let raw = if port > 0 {
        format!("{scheme}://{host}:{port}")
    } else {
        format!("{scheme}://{host}")
    };
    Origin::parse(&raw)
        .map(|o| o.to_string())
        .unwrap_or_else(|| "null".to_owned())
}

/// Profile names reach the data-store id: keep `[A-Za-z0-9_-]`, at most 64.
fn profile_name(policy: &WebViewPolicy) -> String {
    let name: String = policy
        .storage_profile
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(64)
        .collect();
    if name.is_empty() {
        "default".to_owned()
    } else {
        name
    }
}

/// Cookies, storage and cache: ephemeral, the default store, or one store
/// per named profile (`dataStoreForIdentifier:`, macOS 14+; older systems
/// share the default store).
fn data_store(policy: &WebViewPolicy, mtm: MainThreadMarker) -> Retained<WKWebsiteDataStore> {
    // SAFETY: class methods of WKWebsiteDataStore on the main thread; the
    // selector check guards the macOS 14 API on older systems.
    unsafe {
        if policy.ephemeral {
            return WKWebsiteDataStore::nonPersistentDataStore(mtm);
        }
        let profile = profile_name(policy);
        let per_profile = WKWebsiteDataStore::class()
            .metaclass()
            .responds_to(sel!(dataStoreForIdentifier:));
        if profile == "default" || !per_profile {
            return WKWebsiteDataStore::defaultDataStore(mtm);
        }
        let text = ns(&geometry::profile_uuid_string(&profile));
        match NSUUID::initWithUUIDString(NSUUID::alloc(), &text) {
            Some(id) => WKWebsiteDataStore::dataStoreForIdentifier(&id, mtm),
            None => WKWebsiteDataStore::defaultDataStore(mtm),
        }
    }
}

/// Shows an `NSSavePanel` with `name` suggested and returns the file the user
/// picked, or `None` if the panel was cancelled.
///
/// The class is looked up at run time because the crate does not enable the
/// `NSSavePanel` feature of `objc2-app-kit` (no dependency change here); with
/// the feature, these calls become typed. AppKit is already linked.
/// Must run on the main thread: `NSSavePanel` is `@MainActor`, and this is
/// only called from a WebKit delegate method, which runs there.
fn ask_destination(name: &str) -> Option<std::path::PathBuf> {
    /// `NSModalResponseOK`.
    const MODAL_RESPONSE_OK: isize = 1;
    let class = objc2::runtime::AnyClass::get(c"NSSavePanel")?;
    // SAFETY: `savePanel` is a class method returning an autoreleased
    // NSSavePanel; `setNameFieldStringValue:` takes an NSString,
    // `setCanCreateDirectories:` a BOOL and `runModal` returns an NSInteger;
    // `URL` returns an optional NSURL. All on the main thread (see above), and
    // the panel is kept alive by `panel` during the calls.
    unsafe {
        let panel: Option<Retained<AnyObject>> = msg_send![class, savePanel];
        let panel = panel?;
        let _: () = msg_send![&*panel, setNameFieldStringValue: &*ns(name)];
        let _: () = msg_send![&*panel, setCanCreateDirectories: true];
        let response: isize = msg_send![&*panel, runModal];
        if response != MODAL_RESPONSE_OK {
            return None;
        }
        let url: Option<Retained<NSURL>> = msg_send![&*panel, URL];
        url.and_then(|u| u.path())
            .map(|p| std::path::PathBuf::from(p.to_string()))
    }
}

fn rect(frame: geometry::Frame) -> NSRect {
    NSRect::new(
        NSPoint::new(frame.x, frame.y),
        NSSize::new(frame.width, frame.height),
    )
}

fn zero_rect() -> NSRect {
    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0))
}

define_class!(
    // SAFETY: NSView has no subclassing requirements; the class adds no
    // ivars and does not implement Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "IronWebViewContainer"]
    struct Container;

    impl Container {
        /// Top-left origin, like the `Placement` it receives.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl Container {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: `initWithFrame:` is NSView's designated initializer.
        unsafe { msg_send![super(this), initWithFrame: zero_rect()] }
    }
}

/// State shared by the delegates.
struct DelegateIvars {
    sink: Sink,
    /// Allowed pop-ups, each in its own window; closed in `close`.
    popups: std::cell::RefCell<Vec<(Retained<NSWindow>, Retained<WKWebView>)>>,
}

impl DelegateIvars {
    fn new(sink: Sink) -> Self {
        Self {
            sink,
            popups: std::cell::RefCell::new(Vec::new()),
        }
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; the ivars only hold
    // the sink (no Objective-C objects) and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "IronWebViewDelegate"]
    #[ivars = DelegateIvars]
    struct Delegate;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the method signatures match WKNavigationDelegate.
    unsafe impl WKNavigationDelegate for Delegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_action(
            &self,
            _web_view: &WKWebView,
            action: &WKNavigationAction,
            handler: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let sink = &self.ivars().sink;
            // SAFETY: `action` is live for this call (module notes).
            let (url, main_frame, download) = unsafe {
                (
                    url_text(action.request().URL()),
                    action.targetFrame().map(|frame| frame.isMainFrame()),
                    action.shouldPerformDownload(),
                )
            };
            let downloads = sink.with_policy(|p| p.downloads).unwrap_or(false);
            let verdict = if download && !downloads {
                sink.emit(WebViewEvent::DownloadBlocked { url });
                WKNavigationActionPolicy::Cancel
            } else if download {
                // Allowed: it becomes a WKDownload and the destination comes from
                // `decideDestinationUsingResponse`.
                WKNavigationActionPolicy::Download
            } else {
                // Main frame and sub-frames alike, with the same policy
                // function (like the Linux backend). `None` (new window) is
                // left to `createWebViewWithConfiguration`.
                let target = geometry::frame_target(main_frame);
                match geometry::frame_verdict(target, &url, |u| sink.decide(u)) {
                    NavigationDecision::Allow => WKNavigationActionPolicy::Allow,
                    NavigationDecision::Block(reason) => {
                        sink.emit(WebViewEvent::NavigationBlocked { url, reason });
                        WKNavigationActionPolicy::Cancel
                    }
                    NavigationDecision::OpenExternal => {
                        sink.emit(WebViewEvent::ExternalLinkRequested { url });
                        WKNavigationActionPolicy::Cancel
                    }
                }
            };
            handler.call((verdict,));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(
            &self,
            _web_view: &WKWebView,
            response: &WKNavigationResponse,
            handler: &block2::DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            let sink = &self.ivars().sink;
            // SAFETY: `response` is live for this call (module notes).
            let (showable, url) = unsafe {
                (
                    response.canShowMIMEType(),
                    url_text(response.response().URL()),
                )
            };
            let downloads = sink.with_policy(|p| p.downloads).unwrap_or(false);
            if !showable && !downloads {
                sink.emit(WebViewEvent::DownloadBlocked { url });
                handler.call((WKNavigationResponsePolicy::Cancel,));
            } else if !showable {
                handler.call((WKNavigationResponsePolicy::Download,));
            } else {
                handler.call((WKNavigationResponsePolicy::Allow,));
            }
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn did_start(&self, web_view: &WKWebView, _navigation: Option<&WKNavigation>) {
            let url = current_url(web_view);
            self.ivars()
                .sink
                .emit(WebViewEvent::NavigationStarted { url });
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, web_view: &WKWebView, _navigation: Option<&WKNavigation>) {
            let url = current_url(web_view);
            self.ivars()
                .sink
                .emit(WebViewEvent::Loaded { url, success: true });
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            self.failed(web_view, error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(
            &self,
            web_view: &WKWebView,
            _navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            self.failed(web_view, error);
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_became_download(
            &self,
            _web_view: &WKWebView,
            _action: &WKNavigationAction,
            download: &WKDownload,
        ) {
            // SAFETY: `download` is alive during this call; the delegate (this
            // object) lives as long as the backend, and WebKit keeps it weak.
            unsafe { download.setDelegate(Some(ProtocolObject::from_ref(self))) };
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_became_download(
            &self,
            _web_view: &WKWebView,
            _response: &WKNavigationResponse,
            download: &WKDownload,
        ) {
            // SAFETY: as above.
            unsafe { download.setDelegate(Some(ProtocolObject::from_ref(self))) };
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn did_terminate(&self, _web_view: &WKWebView) {
            self.ivars().sink.emit(WebViewEvent::Error(WebViewError::Os(
                "the web content process terminated".to_owned(),
            )));
        }
    }

    // SAFETY: the method signatures match WKUIDelegate.
    unsafe impl WKUIDelegate for Delegate {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_web_view(
            &self,
            web_view: &WKWebView,
            configuration: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            let sink = &self.ivars().sink;
            // SAFETY: `action` is live for this call (module notes).
            let request = unsafe { action.request() };
            let url = url_text(request.URL());
            if !sink.with_policy(|p| p.popups).unwrap_or(false) {
                sink.emit(WebViewEvent::PopupBlocked { url });
                None
            } else if sink.decide(&url) != NavigationDecision::Allow {
                sink.emit(WebViewEvent::NavigationBlocked {
                    url,
                    reason: BlockReason::NotAllowed,
                });
                None
            } else {
                // Allowed: its own window with the configuration WebKit passed
                // (same session), the same guards and no bridge.
                Some(self.open_popup(web_view, configuration))
            }
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn media_permission(
            &self,
            _web_view: &WKWebView,
            origin: &WKSecurityOrigin,
            _frame: &objc2_web_kit::WKFrameInfo,
            kind: WKMediaCaptureType,
            handler: &block2::DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            let sink = &self.ivars().sink;
            let origin = origin_text(origin);
            let kinds: &[PermissionKind] = if kind == WKMediaCaptureType::Camera {
                &[PermissionKind::Camera]
            } else if kind == WKMediaCaptureType::Microphone {
                &[PermissionKind::Microphone]
            } else if kind == WKMediaCaptureType::CameraAndMicrophone {
                &[PermissionKind::Camera, PermissionKind::Microphone]
            } else {
                &[PermissionKind::Other]
            };
            let granted = sink
                .with_policy(|p| kinds.iter().all(|k| p.permission(&origin, *k)))
                .unwrap_or(false);
            handler.call((if granted {
                WKPermissionDecision::Grant
            } else {
                WKPermissionDecision::Deny
            },));
            for kind in kinds {
                sink.emit(WebViewEvent::PermissionDecided {
                    origin: origin.clone(),
                    kind: *kind,
                    granted,
                });
            }
        }
    }

    // SAFETY: the method signature matches WKDownloadDelegate.
    unsafe impl WKDownloadDelegate for Delegate {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn decide_destination(
            &self,
            _download: &WKDownload,
            _response: &NSURLResponse,
            suggested: &NSString,
            handler: &block2::DynBlock<dyn Fn(*mut NSURL)>,
        ) {
            // The user picks the destination in a save panel; nothing is
            // written without that choice. Cancelled or unusable: `nil`
            // cancels the download.
            let name = geometry::suggested_file_name(&suggested.to_string());
            let chosen = ask_destination(&name)
                .and_then(|picked| geometry::chosen_destination(&picked, |p| p.exists()));
            match chosen {
                Some(path) => {
                    let url = NSURL::fileURLWithPath(&ns(&path.to_string_lossy()));
                    handler.call((Retained::as_ptr(&url) as *mut NSURL,));
                }
                None => handler.call((std::ptr::null_mut(),)),
            }
        }
    }

    // SAFETY: the method signature matches WKScriptMessageHandler.
    unsafe impl WKScriptMessageHandler for Delegate {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            let sink = &self.ivars().sink;
            // SAFETY: `message` is live for this call (module notes).
            let (frame, body) = unsafe { (message.frameInfo(), message.body()) };
            // SAFETY: `frame` was just returned by WebKit and is retained.
            let (main_frame, origin) =
                unsafe { (frame.isMainFrame(), origin_text(&frame.securityOrigin())) };
            let Some(body) = body.downcast_ref::<NSString>().map(|s| s.to_string()) else {
                return;
            };
            if !main_frame {
                return;
            }
            // Bridge off (no origins): dropped silently, like WebView2 with
            // web messages disabled.
            let verdict = sink.with_policy(|p| {
                (!p.bridge_origins.is_empty()).then(|| p.validate_message(&origin, &body))
            });
            match verdict {
                Some(Some(Ok(()))) => sink.emit(WebViewEvent::Message { origin, body }),
                Some(Some(Err(reason))) => {
                    sink.emit(WebViewEvent::MessageBlocked { origin, reason })
                }
                _ => {}
            }
        }
    }
);

impl Delegate {
    fn new(sink: Sink, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars::new(sink));
        // SAFETY: NSObject's `init` signature.
        unsafe { msg_send![super(this), init] }
    }

    /// Pop-up allowed in its own window, kept until `close`.
    fn open_popup(
        &self,
        parent: &WKWebView,
        configuration: &WKWebViewConfiguration,
    ) -> Retained<WKWebView> {
        let mtm = self.mtm();
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(800.0, 600.0));
        // SAFETY: the configuration comes from WebKit for this pop-up; all on
        // the main thread; the window is not released on close (it stays
        // retained).
        let (popup, window) = unsafe {
            let popup =
                WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, configuration);
            popup.setNavigationDelegate(Some(ProtocolObject::from_ref(self)));
            popup.setUIDelegate(Some(ProtocolObject::from_ref(self)));
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            (popup, window)
        };
        window.setContentView(Some(&popup));
        let _ = parent;
        window.center();
        window.makeKeyAndOrderFront(None);
        self.ivars()
            .popups
            .borrow_mut()
            .push((window, popup.clone()));
        popup
    }

    /// Closes the pop-ups and releases their delegates.
    fn close_popups(&self) {
        for (window, popup) in self.ivars().popups.borrow_mut().drain(..) {
            // SAFETY: the pop-up is alive on the main thread, closed once.
            unsafe {
                popup.stopLoading();
                popup.setNavigationDelegate(None);
                popup.setUIDelegate(None);
            }
            window.close();
        }
    }

    /// A failed load, except the ones we cancelled ourselves.
    fn failed(&self, web_view: &WKWebView, error: &NSError) {
        let code = error.code();
        let domain = error.domain().to_string();
        let ours = (code == URL_ERROR_CANCELLED && domain == "NSURLErrorDomain")
            || (code == WEBKIT_ERROR_POLICY_CHANGE && domain == "WebKitErrorDomain");
        if ours {
            return;
        }
        let url = current_url(web_view);
        self.ivars().sink.emit(WebViewEvent::Loaded {
            url,
            success: false,
        });
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; the ivars hold no
    // Objective-C objects and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "IronWebViewObserver"]
    #[ivars = DelegateIvars]
    struct Observer;

    impl Observer {
        /// KVO: title, URL and history of the observed WKWebView.
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe(
            &self,
            key_path: Option<&NSString>,
            object: Option<&AnyObject>,
            _change: Option<&AnyObject>,
            _context: *mut c_void,
        ) {
            let (Some(key), Some(webview)) = (
                key_path.map(|k| k.to_string()),
                object.and_then(|o| o.downcast_ref::<WKWebView>()),
            ) else {
                return;
            };
            let sink = &self.ivars().sink;
            // SAFETY: the observed WKWebView is live during the notification.
            unsafe {
                match key.as_str() {
                    "title" => sink.emit(WebViewEvent::TitleChanged(
                        webview.title().map(|t| t.to_string()).unwrap_or_default(),
                    )),
                    "URL" => sink.emit(WebViewEvent::UrlChanged(current_url(webview))),
                    "canGoBack" | "canGoForward" => sink.emit(WebViewEvent::HistoryChanged {
                        can_go_back: webview.canGoBack(),
                        can_go_forward: webview.canGoForward(),
                    }),
                    _ => {}
                }
            }
        }
    }
);

impl Observer {
    fn new(sink: Sink, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars::new(sink));
        // SAFETY: NSObject's `init` signature.
        unsafe { msg_send![super(this), init] }
    }
}

/// State of the own-window delegate.
struct WindowIvars {
    sink: Sink,
    closed: Rc<Cell<bool>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; the ivars hold no
    // Objective-C objects and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "IronWebViewWindowDelegate"]
    #[ivars = WindowIvars]
    struct WindowDelegate;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for WindowDelegate {}

    // SAFETY: the method signature matches NSWindowDelegate.
    unsafe impl NSWindowDelegate for WindowDelegate {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            if !self.ivars().closed.replace(true) {
                self.ivars().sink.emit(WebViewEvent::Closed);
            }
        }
    }
);

impl WindowDelegate {
    fn new(sink: Sink, closed: Rc<Cell<bool>>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(WindowIvars { sink, closed });
        // SAFETY: NSObject's `init` signature.
        unsafe { msg_send![super(this), init] }
    }
}

/// CSP in every frame; the bridge (page shim + isolated forwarder and
/// handler) in the top frame.
fn content_controller(
    config: &WKWebViewConfiguration,
    policy: &WebViewPolicy,
    delegate: &Delegate,
    mtm: MainThreadMarker,
) -> Retained<WKUserContentController> {
    // SAFETY: configuration objects on the main thread; the scripts and
    // strings are retained by the controller.
    unsafe {
        let controller = config.userContentController();
        let start = WKUserScriptInjectionTime::AtDocumentStart;
        if let Some(csp) = policy.csp_script() {
            let script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                WKUserScript::alloc(mtm),
                &ns(&csp),
                start,
                false,
            );
            controller.addUserScript(&script);
        }
        let shim = WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
            WKUserScript::alloc(mtm),
            &ns(bridge::PAGE_SHIM),
            start,
            true,
        );
        controller.addUserScript(&shim);
        let world = WKContentWorld::worldWithName(&ns(bridge::WORLD), mtm);
        let forwarder = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
            WKUserScript::alloc(mtm),
            &ns(bridge::FORWARDER),
            start,
            true,
            &world,
        );
        controller.addUserScript(&forwarder);
        controller.addScriptMessageHandler_contentWorld_name(
            ProtocolObject::from_ref(delegate),
            &world,
            &ns(bridge::HANDLER),
        );
        controller
    }
}

/// `setInspectable:` (macOS 13.3+) when the system has it.
fn set_inspectable(webview: &WKWebView, on: bool) {
    if webview.respondsToSelector(sel!(setInspectable:)) {
        // SAFETY: the selector exists (checked above); main thread.
        unsafe { webview.setInspectable(on) };
    }
}

/// The WKWebView, its views and delegates.
pub(crate) struct WkBackend {
    webview: Retained<WKWebView>,
    controller: Retained<WKUserContentController>,
    container: Option<Retained<Container>>,
    parent: Option<Retained<NSView>>,
    window: Option<Retained<NSWindow>>,
    delegate: Retained<Delegate>,
    observer: Retained<Observer>,
    window_delegate: Option<Retained<WindowDelegate>>,
    sink: Sink,
    /// Own window closed (by the user or by `close`): no `Closed` after it.
    closed: Rc<Cell<bool>>,
    /// `close` already ran.
    done: bool,
}

impl WkBackend {
    pub(crate) fn create(
        sink: Sink,
        policy: &WebViewPolicy,
        spec: Spec,
    ) -> Result<Self, WebViewError> {
        let mtm = MainThreadMarker::new().ok_or_else(|| {
            WebViewError::Os("the macOS WebView must be created on the main thread".to_owned())
        })?;
        let parent = match &spec {
            Spec::Embedded { parent } => {
                // SAFETY: the host passes the content NSView of its live
                // window (`RawWindowHandle::AppKit::ns_view`); retaining it
                // keeps it alive while the container is inside it.
                let view = unsafe { Retained::retain(*parent as *mut NSView) };
                Some(view.ok_or(WebViewError::NoParentWindow)?)
            }
            Spec::Window { .. } => None,
        };

        let delegate = Delegate::new(sink.clone(), mtm);
        let observer = Observer::new(sink.clone(), mtm);
        // SAFETY: configuration and web view created on the main thread.
        let (webview, controller) = unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            config.setWebsiteDataStore(&data_store(policy, mtm));
            // Allowed pop-ups may open without a click (`window.open`), as in
            // WebView2; blocked ones never reach the delegate.
            config
                .preferences()
                .setJavaScriptCanOpenWindowsAutomatically(policy.popups);
            let controller = content_controller(&config, policy, &delegate, mtm);
            let webview =
                WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), zero_rect(), &config);
            webview.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            webview.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            (webview, controller)
        };
        set_inspectable(&webview, policy.devtools);
        for key in OBSERVED {
            // SAFETY: the observer outlives the observation: it is removed in
            // `close` before the backend releases it.
            unsafe {
                webview.addObserver_forKeyPath_options_context(
                    &observer,
                    &ns(key),
                    NSKeyValueObservingOptions::New,
                    std::ptr::null_mut(),
                );
            }
        }

        let closed = Rc::new(Cell::new(false));
        let mut container = None;
        let mut window = None;
        let mut window_delegate = None;
        match spec {
            Spec::Embedded { .. } => {
                let view = Container::new(mtm);
                view.setWantsLayer(true);
                if view.respondsToSelector(sel!(setClipsToBounds:)) {
                    view.setClipsToBounds(true);
                }
                view.addSubview(&webview);
                if let Some(parent) = &parent {
                    parent.addSubview(&view);
                }
                container = Some(view);
            }
            Spec::Window {
                title,
                width,
                height,
            } => {
                let size = NSSize::new(
                    f64::from(width.clamp(200, 16_000)),
                    f64::from(height.clamp(150, 16_000)),
                );
                let style = NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable;
                // SAFETY: window created on the main thread; released-when-
                // closed is turned off right away (we keep it retained).
                let own = unsafe {
                    let own = NSWindow::initWithContentRect_styleMask_backing_defer(
                        NSWindow::alloc(mtm),
                        NSRect::new(NSPoint::new(0.0, 0.0), size),
                        style,
                        NSBackingStoreType::Buffered,
                        false,
                    );
                    own.setReleasedWhenClosed(false);
                    own
                };
                own.setTitle(&ns(&title));
                own.setContentView(Some(&webview));
                let delegate = WindowDelegate::new(sink.clone(), closed.clone(), mtm);
                own.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
                own.center();
                own.makeKeyAndOrderFront(None);
                window = Some(own);
                window_delegate = Some(delegate);
            }
        }

        sink.emit(WebViewEvent::Ready);
        Ok(Self {
            webview,
            controller,
            container,
            parent,
            window,
            delegate,
            observer,
            window_delegate,
            sink,
            closed,
            done: false,
        })
    }

    fn load(&self, url: &str) {
        match NSURL::URLWithString(&ns(url)) {
            Some(url) => {
                let request = NSURLRequest::requestWithURL(&url);
                // SAFETY: live web view on the main thread.
                let _ = unsafe { self.webview.loadRequest(&request) };
            }
            None => self.sink.emit(WebViewEvent::Error(WebViewError::Os(format!(
                "invalid URL: {url}"
            )))),
        }
    }

    /// Pop-ups opened in their own window (hook for the live test).
    pub(crate) fn popup_count(&self) -> usize {
        self.delegate.ivars().popups.borrow().len()
    }

    /// Runs `script` in the page world (live test hook only).
    pub(crate) fn eval(&self, script: &str) {
        let mtm = self.webview.mtm();
        // SAFETY: live web view on the main thread.
        unsafe {
            self.webview
                .evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                    &ns(script),
                    None,
                    &WKContentWorld::pageWorld(mtm),
                    None,
                );
        }
    }
}

impl Backend for WkBackend {
    fn navigate(&mut self, url: &str) {
        if !self.done {
            self.load(url);
        }
    }

    fn navigate_to_string(&mut self, html: &str) {
        if self.done {
            return;
        }
        // `about:blank` origin, allowed by every policy.
        // SAFETY: live web view on the main thread.
        let _ = unsafe { self.webview.loadHTMLString_baseURL(&ns(html), None) };
    }

    fn go_back(&mut self) {
        if !self.done {
            // SAFETY: live web view on the main thread.
            let _ = unsafe { self.webview.goBack() };
        }
    }

    fn go_forward(&mut self) {
        if !self.done {
            // SAFETY: live web view on the main thread.
            let _ = unsafe { self.webview.goForward() };
        }
    }

    fn reload(&mut self) {
        if !self.done {
            // SAFETY: live web view on the main thread.
            let _ = unsafe { self.webview.reload() };
        }
    }

    fn stop(&mut self) {
        if !self.done {
            // SAFETY: live web view on the main thread.
            unsafe { self.webview.stopLoading() };
        }
    }

    fn place(&mut self, placement: Placement) {
        let (Some(container), Some(parent)) = (&self.container, &self.parent) else {
            return;
        };
        let scale = parent
            .window()
            .map(|w| w.backingScaleFactor())
            .unwrap_or(1.0);
        let frame = geometry::container_frame(
            placement.clip,
            scale,
            parent.bounds().size.height,
            parent.isFlipped(),
        );
        container.setFrame(rect(frame));
        self.webview
            .setFrame(rect(geometry::page_frame(placement.page, scale)));
    }

    fn set_visible(&mut self, visible: bool) {
        if let Some(container) = &self.container {
            container.setHidden(!visible);
        }
    }

    fn post_message(&mut self, json: &str) {
        if self.done {
            return;
        }
        let url = current_url(&self.webview);
        if !self
            .sink
            .with_policy(|p| p.bridge_allowed(&url))
            .unwrap_or(false)
        {
            return;
        }
        let mtm = self.webview.mtm();
        // SAFETY: live web view on the main thread; the script string is
        // retained for the call.
        unsafe {
            self.webview
                .evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                    &ns(&bridge::deliver_script(json)),
                    None,
                    &WKContentWorld::pageWorld(mtm),
                    None,
                );
        }
    }

    fn apply_policy(&mut self, policy: &WebViewPolicy) {
        if !self.done {
            set_inspectable(&self.webview, policy.devtools);
        }
    }

    fn close(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        // No `Closed` for a window we close ourselves.
        self.closed.set(true);
        // SAFETY: main thread; the observer was added for exactly these key
        // paths in `create`, and the delegates are detached before release.
        unsafe {
            for key in OBSERVED {
                self.webview
                    .removeObserver_forKeyPath(&self.observer, &ns(key));
            }
            self.webview.stopLoading();
            self.webview.setNavigationDelegate(None);
            self.webview.setUIDelegate(None);
            // The controller retains the handler (the delegate): break it.
            self.controller.removeAllScriptMessageHandlers();
        }
        if let Some(container) = self.container.take() {
            container.removeFromSuperview();
        }
        if let Some(window) = self.window.take() {
            window.setDelegate(None);
            window.close();
        }
        self.window_delegate = None;
        self.delegate.close_popups();
    }
}

impl Drop for WkBackend {
    fn drop(&mut self) {
        self.close();
    }
}

/// Runs the main run loop for `millis` (live test hook only): delegate
/// calls are delivered while it runs.
pub(crate) fn pump(millis: u64) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Accessory);
    let until = objc2_foundation::NSDate::dateWithTimeIntervalSinceNow(millis as f64 / 1000.0);
    objc2_foundation::NSRunLoop::currentRunLoop().runUntilDate(&until);
}
