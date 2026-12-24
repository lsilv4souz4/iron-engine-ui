//! `<iframe>` backend for the web host (wasm32). No `unsafe`.
//!
//! The iframe sits in a clipping `<div>` laid over the canvas (position
//! fixed, in CSS pixels = logical pixels), next to the DOM mirror of the
//! accessibility tree. The browser decides most of the policy itself; what
//! the policy can still express is mapped to iframe attributes:
//! `sandbox` (scripts and forms; its own origin only for a document of
//! another origin than the app's, see `WebViewPolicy::iframe_sandbox`;
//! pop-ups and downloads only when allowed), `allow` (permissions granted to the origin), `csp` (where the
//! browser supports it) and `referrerpolicy`. Back/forward use our own
//! history, because a cross-origin iframe's history and title are not
//! readable: the title is the URL.

use iron_webview_core::{
    Backend, FrameContent, NavigationDecision, Placement, Sink, WebViewError, WebViewEvent,
    WebViewPolicy,
};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, HtmlIFrameElement, MessageEvent};

pub(crate) struct IframeBackend {
    container: Option<HtmlElement>,
    frame: Option<HtmlIFrameElement>,
    /// `true` for the "own window" mode: a new browser tab.
    tab: bool,
    sink: Sink,
    /// URL shown now; `None` for inline HTML (`srcdoc`) or nothing yet.
    /// The sandbox depends on it.
    shown: Option<String>,
    history: Rc<RefCell<History>>,
    on_load: Option<Closure<dyn FnMut()>>,
    on_message: Option<Closure<dyn FnMut(MessageEvent)>>,
    scale: f64,
}

#[derive(Default)]
struct History {
    entries: Vec<String>,
    index: usize,
}

fn js_error(context: &str) -> WebViewError {
    WebViewError::Os(format!("DOM: {context}"))
}

impl IframeBackend {
    pub(crate) fn create(sink: Sink, policy: &WebViewPolicy) -> Result<Self, WebViewError> {
        let window = web_sys::window().ok_or_else(|| js_error("no window"))?;
        let document = window.document().ok_or_else(|| js_error("no document"))?;
        let container: HtmlElement = document
            .create_element("div")
            .map_err(|_| js_error("div"))?
            .dyn_into()
            .map_err(|_| js_error("div cast"))?;
        let frame: HtmlIFrameElement = document
            .create_element("iframe")
            .map_err(|_| js_error("iframe"))?
            .dyn_into()
            .map_err(|_| js_error("iframe cast"))?;
        let style = container.style();
        for (k, v) in [
            ("position", "fixed"),
            ("overflow", "hidden"),
            ("display", "none"),
            ("border", "0"),
            ("z-index", "1"),
        ] {
            let _ = style.set_property(k, v);
        }
        let fstyle = frame.style();
        for (k, v) in [("position", "absolute"), ("border", "0")] {
            let _ = fstyle.set_property(k, v);
        }
        apply_attributes(&frame, policy, FrameContent::Inline);
        let _ = container.append_child(&frame);
        if let Some(body) = document.body() {
            let _ = body.append_child(&container);
        }
        let history = Rc::new(RefCell::new(History::default()));
        let load_sink = sink.clone();
        let load_history = history.clone();
        // Known limitation: `Loaded` always says `success: true`. A
        // browser gives an iframe no reliable failure signal: a network or
        // TLS error still fires `load`, once the browser has shown its own
        // error page, and the page cannot be read from here when it is of
        // another origin or sandboxed. Nothing in this backend can tell the
        // two apart, so the flag is not a measure of the load.
        let on_load = Closure::<dyn FnMut()>::new(move || {
            let url = {
                let h = load_history.borrow();
                h.entries.get(h.index).cloned().unwrap_or_default()
            };
            load_sink.emit(WebViewEvent::Loaded { url, success: true });
        });
        frame.set_onload(Some(on_load.as_ref().unchecked_ref()));
        let msg_sink = sink.clone();
        let msg_frame = frame.clone();
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            // Only messages from this iframe's window.
            let from_frame = match (event.source(), msg_frame.content_window()) {
                (Some(source), Some(window)) => js_sys::Object::is(&source, window.as_ref()),
                _ => false,
            };
            if !from_frame {
                return;
            }
            let origin = event.origin();
            let body = event.data().as_string().unwrap_or_default();
            match msg_sink.with_policy(|p| p.validate_message(&origin, &body)) {
                Some(Ok(())) => msg_sink.emit(WebViewEvent::Message { origin, body }),
                Some(Err(reason)) => msg_sink.emit(WebViewEvent::MessageBlocked { origin, reason }),
                None => {}
            }
        });
        let _ =
            window.add_event_listener_with_callback("message", on_message.as_ref().unchecked_ref());
        sink.emit(WebViewEvent::Ready);
        Ok(Self {
            container: Some(container),
            frame: Some(frame),
            tab: false,
            sink,
            shown: None,
            history,
            on_load: Some(on_load),
            on_message: Some(on_message),
            scale: window.device_pixel_ratio(),
        })
    }

    /// "Own window" on the web: a new tab, opened with `noopener`.
    pub(crate) fn create_tab(sink: Sink, _policy: &WebViewPolicy) -> Result<Self, WebViewError> {
        sink.emit(WebViewEvent::Ready);
        Ok(Self {
            container: None,
            frame: None,
            tab: true,
            sink,
            shown: None,
            history: Rc::new(RefCell::new(History::default())),
            on_load: None,
            on_message: None,
            scale: 1.0,
        })
    }

    fn load(&mut self, url: &str, push: bool) {
        if self.tab {
            if let Some(window) = web_sys::window() {
                let _ = window.open_with_url_and_target_and_features(
                    url,
                    "_blank",
                    "noopener,noreferrer",
                );
            }
            return;
        }
        if let Some(frame) = &self.frame {
            if let Some(policy) = self.sink.with_policy(Clone::clone) {
                apply_attributes(frame, &policy, FrameContent::Url(url));
                set_allow(frame, &policy, url);
            }
            frame.set_src(url);
            self.shown = Some(url.to_owned());
        }
        {
            let mut h = self.history.borrow_mut();
            if push {
                let keep = if h.entries.is_empty() { 0 } else { h.index + 1 };
                h.entries.truncate(keep);
                h.entries.push(url.to_owned());
                h.index = h.entries.len() - 1;
            }
        }
        let (back, forward) = {
            let h = self.history.borrow();
            (h.index > 0, h.index + 1 < h.entries.len())
        };
        self.sink.emit(WebViewEvent::NavigationStarted {
            url: url.to_owned(),
        });
        self.sink.emit(WebViewEvent::UrlChanged(url.to_owned()));
        self.sink.emit(WebViewEvent::TitleChanged(url.to_owned()));
        self.sink.emit(WebViewEvent::HistoryChanged {
            can_go_back: back,
            can_go_forward: forward,
        });
    }

    fn step(&mut self, delta: isize) {
        let url = {
            let mut h = self.history.borrow_mut();
            let Ok(next) = usize::try_from(h.index as isize + delta) else {
                return;
            };
            let Some(url) = h.entries.get(next).cloned() else {
                return;
            };
            h.index = next;
            url
        };
        if self.sink.decide(&url) == NavigationDecision::Allow {
            self.load(&url, false);
        }
    }
}

/// The web host's `location.origin`, or `""` when there is no page.
fn host_origin() -> String {
    web_sys::window()
        .and_then(|w| w.location().origin().ok())
        .unwrap_or_default()
}

/// Sets the `allow` attribute to the permissions `policy` grants to the
/// origin of `url`. Every navigation path calls it, so a document never
/// keeps the grants of the one shown before.
fn set_allow(frame: &HtmlIFrameElement, policy: &WebViewPolicy, url: &str) {
    let allow: Vec<&str> = policy.granted_for(url).iter().map(|k| k.as_str()).collect();
    let _ = frame.set_attribute("allow", &allow.join("; "));
}

fn apply_attributes(frame: &HtmlIFrameElement, policy: &WebViewPolicy, content: FrameContent<'_>) {
    let host = host_origin();
    let _ = frame.set_attribute("sandbox", &policy.iframe_sandbox(content, &host));
    let _ = frame.set_attribute("referrerpolicy", "strict-origin-when-cross-origin");
    match &policy.csp {
        Some(csp) => {
            let _ = frame.set_attribute("csp", csp);
        }
        None => {
            let _ = frame.remove_attribute("csp");
        }
    }
}

impl Backend for IframeBackend {
    fn navigate(&mut self, url: &str) {
        self.load(url, true);
    }
    fn navigate_to_string(&mut self, html: &str) {
        if let Some(frame) = &self.frame {
            // The sandbox first: inline HTML runs in the app's origin, and
            // the attribute only counts for the next document.
            // Inline HTML runs in the host's origin (see `FrameContent::Inline`),
            // so its `allow` is the host origin's grants, as for a URL.
            if let Some(policy) = self.sink.with_policy(Clone::clone) {
                apply_attributes(frame, &policy, FrameContent::Inline);
                set_allow(frame, &policy, &host_origin());
            }
            frame.set_srcdoc(html);
            self.shown = None;
        }
        self.sink
            .emit(WebViewEvent::UrlChanged("about:srcdoc".to_owned()));
    }
    fn go_back(&mut self) {
        self.step(-1);
    }
    fn go_forward(&mut self) {
        self.step(1);
    }
    fn reload(&mut self) {
        let url = {
            let h = self.history.borrow();
            h.entries.get(h.index).cloned()
        };
        if let Some(url) = url {
            self.load(&url, false);
        }
    }
    fn stop(&mut self) {}
    fn place(&mut self, placement: Placement) {
        let (Some(container), Some(frame)) = (&self.container, &self.frame) else {
            return;
        };
        // Placement is in physical pixels; CSS wants logical ones.
        let s = if self.scale > 0.0 { self.scale } else { 1.0 };
        let css = |v: i32| format!("{}px", f64::from(v) / s);
        let c = placement.clip;
        let p = placement.page;
        let style = container.style();
        let _ = style.set_property("left", &css(c.x));
        let _ = style.set_property("top", &css(c.y));
        let _ = style.set_property("width", &css(c.width));
        let _ = style.set_property("height", &css(c.height));
        let fstyle = frame.style();
        let _ = fstyle.set_property("left", &css(p.x));
        let _ = fstyle.set_property("top", &css(p.y));
        let _ = fstyle.set_property("width", &css(p.width));
        let _ = fstyle.set_property("height", &css(p.height));
    }
    fn set_visible(&mut self, visible: bool) {
        if let Some(container) = &self.container {
            let _ = container
                .style()
                .set_property("display", if visible { "block" } else { "none" });
        }
    }
    fn post_message(&mut self, json: &str) {
        let Some(frame) = &self.frame else { return };
        let url = {
            let h = self.history.borrow();
            h.entries.get(h.index).cloned().unwrap_or_default()
        };
        let Some(origin) = iron_webview_core::url::Origin::parse(&url) else {
            return;
        };
        if let Some(window) = frame.content_window() {
            let _ =
                window.post_message(&wasm_bindgen::JsValue::from_str(json), &origin.to_string());
        }
    }
    fn apply_policy(&mut self, policy: &WebViewPolicy) {
        if let Some(frame) = &self.frame {
            let content = match &self.shown {
                Some(url) => FrameContent::Url(url),
                None => FrameContent::Inline,
            };
            apply_attributes(frame, policy, content);
        }
    }
    fn close(&mut self) {
        if let (Some(window), Some(cb)) = (web_sys::window(), &self.on_message) {
            let _ =
                window.remove_event_listener_with_callback("message", cb.as_ref().unchecked_ref());
        }
        if let Some(container) = self.container.take() {
            container.remove();
        }
        self.frame = None;
        self.on_load = None;
        self.on_message = None;
    }
}

impl Drop for IframeBackend {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_webview_core::{PermissionKind, SinkTarget};
    use wasm_bindgen_test::wasm_bindgen_test;

    /// A real `<iframe>` of this page, or `None` where there is no page
    /// (Node).
    fn frame() -> Option<(HtmlIFrameElement, String)> {
        let window = web_sys::window()?;
        let host = window.location().origin().ok()?;
        let frame = window
            .document()?
            .create_element("iframe")
            .ok()?
            .dyn_into::<HtmlIFrameElement>()
            .ok()?;
        Some((frame, host))
    }

    fn tokens(frame: &HtmlIFrameElement) -> Vec<String> {
        frame
            .get_attribute("sandbox")
            .unwrap_or_default()
            .split(' ')
            .map(str::to_owned)
            .collect()
    }

    /// The attribute the browser reads never pairs `allow-scripts`
    /// with `allow-same-origin` for content of the app's own origin.
    #[wasm_bindgen_test]
    fn the_iframe_is_sandboxed_from_the_apps_own_origin() {
        let Some((frame, host)) = frame() else {
            wasm_bindgen_test::console_log!("SKIPPED (no browser): the test needs a page");
            return;
        };
        let policy = WebViewPolicy::default();
        let same = "allow-same-origin".to_owned();

        apply_attributes(&frame, &policy, FrameContent::Inline);
        assert!(
            !tokens(&frame).contains(&same),
            "inline: {:?}",
            tokens(&frame)
        );

        let own = format!("{host}/page.html");
        apply_attributes(&frame, &policy, FrameContent::Url(&own));
        assert!(
            !tokens(&frame).contains(&same),
            "{own}: {:?}",
            tokens(&frame)
        );

        apply_attributes(&frame, &policy, FrameContent::Url("https://other.example/"));
        assert!(
            tokens(&frame).contains(&same),
            "another origin keeps its own"
        );

        // Back to inline HTML after a foreign page: the attribute follows.
        apply_attributes(&frame, &policy, FrameContent::Inline);
        assert!(
            !tokens(&frame).contains(&same),
            "inline again: {:?}",
            tokens(&frame)
        );
        assert!(tokens(&frame).contains(&"allow-scripts".to_owned()));
    }

    /// Test sink: records the events and holds one policy. Each test builds
    /// its own, so no state is shared between tests.
    struct TestSink {
        policy: WebViewPolicy,
        events: RefCell<Vec<WebViewEvent>>,
    }

    impl SinkTarget for TestSink {
        fn emit(&self, event: WebViewEvent) {
            self.events.borrow_mut().push(event);
        }
        fn decide(&self, url: &str) -> NavigationDecision {
            self.policy.decide_navigation(url)
        }
        fn visit_policy(&self, f: &mut dyn FnMut(&WebViewPolicy)) -> bool {
            f(&self.policy);
            true
        }
    }

    /// The `allow` attribute the browser reads, `""` when it is absent.
    fn allow_of(backend: &IframeBackend) -> String {
        backend
            .frame
            .as_ref()
            .and_then(|f| f.get_attribute("allow"))
            .unwrap_or_default()
    }

    /// Inline HTML gets the `allow` list of the host origin, as a URL
    /// of the host does; the grants of the page loaded before do not stay.
    #[wasm_bindgen_test]
    fn inline_html_gets_the_hosts_allow_list_not_the_last_pages() {
        let Some((_, host)) = frame() else {
            wasm_bindgen_test::console_log!("SKIPPED (no browser): the test needs a page");
            return;
        };
        let foreign = "http://127.0.0.1:9";
        let policy = WebViewPolicy {
            permissions: vec![
                (host.clone(), PermissionKind::Camera),
                (foreign.to_owned(), PermissionKind::Microphone),
            ],
            ..WebViewPolicy::default()
        };
        let sink = Sink::new(Rc::new(TestSink {
            policy: policy.clone(),
            events: RefCell::new(Vec::new()),
        }));
        let created = IframeBackend::create(sink, &policy);
        assert!(created.is_ok(), "the iframe backend is created on a page");
        let Ok(mut backend) = created else {
            return;
        };

        backend.navigate(&format!("{foreign}/"));
        assert_eq!(
            allow_of(&backend),
            "microphone",
            "the foreign page's grants"
        );

        backend.navigate_to_string("<p>inline</p>");
        assert_eq!(
            allow_of(&backend),
            "camera",
            "inline HTML takes the host origin's grants, not the last page's"
        );
    }
}
