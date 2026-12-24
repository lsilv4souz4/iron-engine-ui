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
use windows::core::HSTRING;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, FindWindowW, PeekMessageW, SendMessageW, TranslateMessage, MSG, PM_REMOVE,
    WM_CLOSE,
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
    /// The view right after `create_window`: the engine is still starting.
    fn starting(policy: WebViewPolicy, title: &str) -> Result<Self, String> {
        let recorder = Rc::new(Recorder {
            events: RefCell::new(Vec::new()),
            policy: policy.clone(),
        });
        let sink = Sink::new(recorder.clone());
        let view = iron_webview_windows::create_window(sink, &policy, title, 500, 400)
            .map_err(|e| format!("{e:?}"))?;
        Ok(Self { recorder, view })
    }

    fn open(policy: WebViewPolicy) -> Result<Self, String> {
        let live = Self::starting(policy, "live")?;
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

/// Pumps until what an earlier view asked of WebView2 has been answered: a
/// view created after it gets to `Ready`, and then the queue has one more
/// second to deliver anything late.
fn let_earlier_answers_arrive() -> Result<(), String> {
    let _later = Live::open(policy(&[]))?;
    pump(Duration::from_secs(1), || false);
    Ok(())
}

/// A view dropped while WebView2 is still being created is gone for the app:
/// the answers that arrive later report nothing.
#[test]
fn a_view_dropped_while_starting_reports_nothing() -> Result<(), String> {
    let _one = ONE_AT_A_TIME.lock().map_err(|e| e.to_string())?;
    let Live { recorder, view } = Live::starting(policy(&[]), "dropped while starting")?;
    drop(view);
    let_earlier_answers_arrive()?;
    let events = recorder.events.borrow();
    if events.is_empty() {
        Ok(())
    } else {
        Err(format!("events after the drop: {events:?}"))
    }
}

/// The user closes the window while WebView2 is still being created, at
/// several points of the start: `Closed` arrives once and is the last event.
/// The backend stays alive, as it does until the app reacts.
#[test]
fn closed_is_the_last_event_of_a_window_closed_while_starting() -> Result<(), String> {
    let _one = ONE_AT_A_TIME.lock().map_err(|e| e.to_string())?;
    for wait_ms in [0, 30, 100, 300] {
        let title = format!("closed after {wait_ms} ms");
        let live = Live::starting(policy(&[]), &title)?;
        if wait_ms > 0 {
            pump(Duration::from_millis(wait_ms), || false);
        }
        // SAFETY: the title outlives the call.
        let hwnd = unsafe { FindWindowW(None, &HSTRING::from(title.as_str())) }
            .map_err(|e| format!("{title}: window not found: {e}"))?;
        // SAFETY: a live window of this thread; the message carries no pointer.
        unsafe { SendMessageW(hwnd, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0))) };
        if !live.has(|e| matches!(e, WebViewEvent::Closed)) {
            return Err(format!("{title}: no Closed event"));
        }
        let_earlier_answers_arrive()?;
        let events = live.recorder.events.borrow();
        let closed = events
            .iter()
            .filter(|e| matches!(e, WebViewEvent::Closed))
            .count();
        if closed != 1 || !matches!(events.last(), Some(WebViewEvent::Closed)) {
            return Err(format!("{title}: Closed is not the last event: {events:?}"));
        }
    }
    Ok(())
}
