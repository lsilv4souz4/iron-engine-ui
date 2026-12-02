//! Live WebView2 tests: real runtime, pages served on loopback.
//!
//! Every test creates a real WebView2 in its own top-level window, pumps the
//! window messages of the test thread (WebView2 completes through them) and
//! serves pages from loopback `TcpListener`s. The tests run one at a time
//! because each one owns the message loop of the thread that runs it.
#![cfg(target_os = "windows")]
#![allow(unsafe_code)]

use iron_webview_core::{
    Backend, NavigationDecision, Sink, SinkTarget, WebViewEvent, WebViewPolicy,
};
use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
};

/// One WebView2 at a time per process: the tests share the user data folder.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// A loopback HTTP server that records the path of every request it gets.
struct Server {
    port: u16,
    hits: Arc<Mutex<Vec<String>>>,
}

impl Server {
    /// Serves `body` (as HTML) for every path.
    fn start(body: impl Fn(u16) -> String + Send + 'static) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let hits = Arc::new(Mutex::new(Vec::new()));
        let seen = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                answer(stream, &seen, &body(port));
            }
        });
        Ok(Self { port, hits })
    }

    fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn hits(&self) -> Vec<String> {
        self.hits.lock().map(|h| h.clone()).unwrap_or_default()
    }

    fn was_hit(&self, path: &str) -> bool {
        self.hits().iter().any(|p| p == path)
    }
}

fn answer(mut stream: TcpStream, hits: &Mutex<Vec<String>>, body: &str) {
    let mut buf = [0u8; 2048];
    let n = stream.read(&mut buf).unwrap_or(0);
    let head = String::from_utf8_lossy(buf.get(..n).unwrap_or_default()).into_owned();
    let path = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("")
        .to_owned();
    if path != "/favicon.ico" {
        if let Ok(mut hits) = hits.lock() {
            hits.push(path);
        }
    }
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(reply.as_bytes());
}

/// Events and policy of one WebView under test.
struct Recorder {
    events: RefCell<Vec<WebViewEvent>>,
    policy: WebViewPolicy,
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

/// Runs the window messages of this thread until `done` or `timeout`.
fn pump(timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        let mut msg = MSG::default();
        // SAFETY: `msg` is a valid out-pointer; messages of this thread only.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            // SAFETY: `msg` was just filled in by PeekMessageW.
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    done()
}

/// A WebView2 in its own window, ready to navigate.
struct Live {
    recorder: Rc<Recorder>,
    view: Box<dyn Backend>,
}

impl Live {
    fn open(policy: WebViewPolicy) -> Result<Self, String> {
        let recorder = Rc::new(Recorder {
            events: RefCell::new(Vec::new()),
            policy: policy.clone(),
        });
        let sink = Sink::new(recorder.clone());
        let view = iron_webview_windows::create_window(sink, &policy, "live", 500, 400)
            .map_err(|e| format!("{e:?}"))?;
        let live = Self { recorder, view };
        if !pump(Duration::from_secs(30), || {
            live.has(|e| matches!(e, WebViewEvent::Ready))
        }) {
            return Err(format!(
                "no Ready event: {:?}",
                live.recorder.events.borrow()
            ));
        }
        Ok(live)
    }

    fn has(&self, f: impl Fn(&WebViewEvent) -> bool) -> bool {
        self.recorder.events.borrow().iter().any(f)
    }

    fn loaded(&self, prefix: &str) -> bool {
        self.has(
            |e| matches!(e, WebViewEvent::Loaded { url, success: true } if url.starts_with(prefix)),
        )
    }
}

fn policy(allowed: &[&Server]) -> WebViewPolicy {
    WebViewPolicy {
        // In-private: the tests leave no profile behind.
        ephemeral: true,
        ..WebViewPolicy::allow_only(allowed.iter().map(|s| s.origin()))
    }
}

/// Subframe outside the list: page A is allowed and embeds an
/// `<iframe>` of loopback port B, which the list does not contain.
#[test]
fn a_subframe_outside_the_list_is_blocked() -> Result<(), String> {
    let _one = ONE_AT_A_TIME.lock().map_err(|e| e.to_string())?;
    let framed = Server::start(|_| {
        "<html><body>framed<script>fetch('/ran')</script></body></html>".to_owned()
    })?;
    let frame_url = format!("{}/frame", framed.origin());
    let page = Server::start(move |_| {
        format!("<html><body>main<iframe src=\"{frame_url}\"></iframe></body></html>")
    })?;

    // Control: with B on the list the iframe does load. Without it a blocked
    // frame would prove nothing (the probe could be unable to see a frame).
    let mut open = Live::open(policy(&[&page, &framed]))?;
    open.view.navigate(&format!("{}/", page.origin()));
    if !pump(Duration::from_secs(20), || framed.was_hit("/ran")) {
        return Err(format!(
            "control: the allowed iframe never loaded; page hits {:?}",
            page.hits()
        ));
    }
    drop(open);

    // Case: B is not on the list.
    let other = Server::start(|_| {
        "<html><body>framed<script>fetch('/ran')</script></body></html>".to_owned()
    })?;
    let frame_url = format!("{}/frame", other.origin());
    let page = Server::start(move |_| {
        format!("<html><body>main<iframe src=\"{frame_url}\"></iframe></body></html>")
    })?;
    let mut blocked = Live::open(policy(&[&page]))?;
    blocked.view.navigate(&format!("{}/", page.origin()));
    if !pump(Duration::from_secs(20), || blocked.loaded(&page.origin())) {
        return Err(format!(
            "page A did not load: {:?}",
            blocked.recorder.events.borrow()
        ));
    }
    // Give a wrongly allowed frame time to reach the server.
    pump(Duration::from_secs(3), || other.was_hit("/ran"));
    if other.was_hit("/ran") {
        return Err(format!(
            "the iframe outside the list ran its script; events {:?}; hits {:?}",
            blocked.recorder.events.borrow(),
            other.hits()
        ));
    }
    if !blocked.has(
        |e| matches!(e, WebViewEvent::NavigationBlocked { url, .. } if url.ends_with("/frame")),
    ) {
        return Err(format!(
            "no NavigationBlocked for the frame: {:?}",
            blocked.recorder.events.borrow()
        ));
    }
    Ok(())
}

/// Popup: with `popups = true` and an allowed URL no window may
/// be born without the policy. Until a child window with the same policy
/// exists, the popup stays blocked.
#[test]
fn an_allowed_popup_does_not_open_a_window_without_policy() -> Result<(), String> {
    let _one = ONE_AT_A_TIME.lock().map_err(|e| e.to_string())?;
    let page = Server::start(|_| {
        "<html><body>main<script>window.open('/popup');</script></body></html>".to_owned()
    })?;
    let mut allowed = policy(&[&page]);
    allowed.popups = true;
    let mut view = Live::open(allowed)?;
    view.view.navigate(&format!("{}/", page.origin()));
    if !pump(Duration::from_secs(20), || view.loaded(&page.origin())) {
        return Err(format!(
            "page did not load: {:?}",
            view.recorder.events.borrow()
        ));
    }
    pump(Duration::from_secs(4), || page.was_hit("/popup"));
    if page.was_hit("/popup") {
        return Err("a popup window loaded /popup without any policy".to_owned());
    }
    if !view.has(|e| matches!(e, WebViewEvent::PopupBlocked { url } if url.ends_with("/popup"))) {
        return Err(format!(
            "no PopupBlocked: {:?}",
            view.recorder.events.borrow()
        ));
    }
    Ok(())
}

/// HTML above the 2 MB limit of `NavigateToString`: the engine refuses it.
fn oversized_html() -> String {
    format!("<html><body>{}</body></html>", "x".repeat(3 * 1024 * 1024))
}

/// The refusal of an oversized HTML load must reach the app as an error
/// event, not vanish inside the backend.
#[test]
fn oversized_html_is_reported_as_an_error() -> Result<(), String> {
    let _one = ONE_AT_A_TIME.lock().map_err(|e| e.to_string())?;
    let page = Server::start(|_| "<html><body>ok</body></html>".to_owned())?;
    let mut view = Live::open(policy(&[&page]))?;
    view.view.navigate_to_string(&oversized_html());
    if !pump(Duration::from_secs(20), || {
        view.has(|e| matches!(e, WebViewEvent::Error(_)))
    }) {
        return Err(format!(
            "the refused HTML was not reported: {:?}",
            view.recorder.events.borrow()
        ));
    }
    Ok(())
}

/// Second half: after a refused HTML load `expect_html` must not stay on,
/// so the next `data:` navigation (not the app's HTML) is judged by the policy.
#[test]
fn a_refused_html_does_not_let_the_next_data_url_through() -> Result<(), String> {
    let _one = ONE_AT_A_TIME.lock().map_err(|e| e.to_string())?;
    let page = Server::start(|_| "<html><body>ok</body></html>".to_owned())?;
    let mut view = Live::open(policy(&[&page]))?;
    view.view.navigate_to_string(&oversized_html());
    view.view.navigate("data:text/html,<p>smuggled</p>");
    // Wait for the policy's verdict on the data: URL, whatever it is.
    if !pump(Duration::from_secs(20), || {
        view.has(|e| {
            matches!(e, WebViewEvent::NavigationBlocked { url, .. } | WebViewEvent::NavigationStarted { url } if url.starts_with("data:"))
        })
    }) {
        return Err(format!(
            "no verdict for the data: URL: {:?}",
            view.recorder.events.borrow()
        ));
    }
    if view
        .has(|e| matches!(e, WebViewEvent::NavigationStarted { url } if url.starts_with("data:")))
    {
        return Err(format!(
            "a data: URL passed as if it were the app's HTML: {:?}",
            view.recorder.events.borrow()
        ));
    }
    Ok(())
}
