//! Live round trip through WKWebView, like `live_bridge_and_policy` of
//! `iron-webview-linux`: `Ready`, a successful load, the title, the bridge
//! both ways (and the isolation of the WebKit handler) and a blocked
//! navigation. Needs a GUI session and network:
//! `cargo test -p iron-webview-macos -- --ignored`.
//!
//! AppKit only works on the main thread, which the libtest harness does not
//! give to tests, so this file is its own `main` (`harness = false`) and
//! skips unless `--ignored` is passed, like an `#[ignore]` test.

#[cfg(target_os = "macos")]
mod live {
    use iron_webview_core::{
        BlockReason, NavigationDecision, Sink, SinkTarget, WebViewEvent, WebViewPolicy,
    };
    use iron_webview_macos::live_test::{pump, TestWindow};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    struct Recorder {
        policy: WebViewPolicy,
        events: RefCell<Vec<WebViewEvent>>,
    }

    impl SinkTarget for Recorder {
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

    /// Runs the run loop until `found` or 30 s.
    fn wait_for(recorder: &Recorder, found: impl Fn(&WebViewEvent) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(30) {
            pump(50);
            if recorder.events.borrow().iter().any(&found) {
                return true;
            }
        }
        false
    }

    /// Returns the first failed step, or `None` when everything passed.
    pub(super) fn live_bridge_and_policy() -> Option<String> {
        let mut policy = WebViewPolicy::allow_only(["https://example.com"]);
        policy.bridge_origins = vec!["https://example.com".to_owned()];
        let recorder = Rc::new(Recorder {
            policy: policy.clone(),
            events: RefCell::new(Vec::new()),
        });
        let sink = Sink::new(recorder.clone());
        let mut window = match TestWindow::create(sink, &policy) {
            Ok(window) => window,
            Err(error) => return Some(format!("create: {error}")),
        };
        let fail = |step: &str| Some(format!("{step}; events: {:?}", recorder.events.borrow()));

        if !wait_for(&recorder, |e| *e == WebViewEvent::Ready) {
            return fail("Ready");
        }
        window.backend().navigate("https://example.com/");
        if !wait_for(&recorder, |e| {
            matches!(e, WebViewEvent::Loaded { success: true, .. })
        }) {
            return fail("Loaded");
        }
        if !wait_for(
            &recorder,
            |e| matches!(e, WebViewEvent::TitleChanged(t) if t.contains("Example")),
        ) {
            return fail("TitleChanged");
        }

        window.eval(
            "window.chrome.webview.addEventListener('message', function (e) { \
               window.chrome.webview.postMessage({ echo: e.data, \
                 handler: typeof (window.webkit && window.webkit.messageHandlers \
                   && window.webkit.messageHandlers.ironBridge) }); });",
        );
        pump(200);
        window.backend().post_message(r#"{"x":"a\"b"}"#);
        let expected = r#"{"echo":{"x":"a\"b"},"handler":"undefined"}"#;
        if !wait_for(&recorder, |e| {
            matches!(e, WebViewEvent::Message { origin, body }
                if origin == "https://example.com" && body == expected)
        }) {
            return fail("bridge round trip");
        }

        window.eval("location.href = 'https://www.iana.org/';");
        if !wait_for(&recorder, |e| {
            matches!(e, WebViewEvent::NavigationBlocked { url, reason: BlockReason::NotAllowed }
                if url.starts_with("https://www.iana.org"))
        }) {
            return fail("NavigationBlocked");
        }
        window.backend().close();
        pump(100);
        live_popup_opens_in_its_own_window()
    }

    /// With pop-ups allowed, `window.open` opens its own window.
    fn live_popup_opens_in_its_own_window() -> Option<String> {
        let mut policy = WebViewPolicy::allow_only(["https://example.com"]);
        policy.popups = true;
        let recorder = Rc::new(Recorder {
            policy: policy.clone(),
            events: RefCell::new(Vec::new()),
        });
        let mut window = match TestWindow::create(Sink::new(recorder.clone()), &policy) {
            Ok(window) => window,
            Err(error) => return Some(format!("create (pop-up): {error}")),
        };
        window.backend().navigate("https://example.com/");
        if !wait_for(&recorder, |e| {
            matches!(e, WebViewEvent::Loaded { success: true, .. })
        }) {
            return Some("pop-up: the page did not load".into());
        }
        window.eval("window.open('https://example.com/?popup=1');");
        let start = Instant::now();
        while window.popup_count() == 0 && start.elapsed() < Duration::from_secs(15) {
            pump(50);
        }
        let opened = window.popup_count();
        window.backend().close();
        pump(100);
        if opened == 1 && window.popup_count() == 0 {
            None
        } else {
            Some(format!(
                "pop-up: opened {opened}, after close {}",
                window.popup_count()
            ))
        }
    }
}

fn main() -> std::process::ExitCode {
    let ignored = std::env::args().any(|arg| arg == "--ignored" || arg == "--include-ignored");
    println!("\nrunning 1 test");
    if !ignored || cfg!(not(target_os = "macos")) {
        println!("test live_bridge_and_policy ... ignored, needs a GUI session and network");
        println!("\ntest result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n");
        return std::process::ExitCode::SUCCESS;
    }
    #[cfg(target_os = "macos")]
    if let Some(failure) = live::live_bridge_and_policy() {
        println!("test live_bridge_and_policy ... FAILED\n\n{failure}");
        println!(
            "\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n"
        );
        return std::process::ExitCode::FAILURE;
    }
    println!("test live_bridge_and_policy ... ok");
    println!("\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n");
    std::process::ExitCode::SUCCESS
}
