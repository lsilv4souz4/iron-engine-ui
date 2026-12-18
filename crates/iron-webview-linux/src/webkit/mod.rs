//! UI-thread side of the WebKitGTK backend: the GTK thread, the command
//! queue to it and the event channel back.
//!
//! Commands go through `glib::MainContext::invoke` on the default context,
//! which the GTK thread owns (acquired by `gtk::init`), so they run there in
//! order. Events come back through an `mpsc` channel; the first event of a
//! batch posts one job on the host's `UiPoster`, which drains the channel
//! into the (non-`Send`) [`Sink`] on the UI thread.

mod bridge;
mod engine;
mod x11;

use iron_engine_runtime::conductor::{current_ui_poster, UiPoster};
use iron_webview_core::{Backend, Placement, Sink, WebViewError, WebViewEvent, WebViewPolicy};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use webkit6::glib;

/// What to create.
pub(crate) enum Spec {
    /// Embedded in the widget rectangle (X11 window id, or `None` on Wayland).
    Embedded { parent: Option<isize> },
    /// Own top-level window.
    Window {
        title: String,
        width: u32,
        height: u32,
    },
}

/// A command for the GTK side of one view.
#[derive(Debug, Clone)]
pub(crate) enum Cmd {
    Navigate(String),
    Html(String),
    Back,
    Forward,
    Reload,
    Stop,
    Post(String),
    Place(Placement),
    Visible(bool),
    Policy(Box<WebViewPolicy>),
    /// Test only: runs a script in the page world.
    #[cfg(test)]
    Eval(String),
    Close,
}

/// `Send` path from the GTK thread to the UI thread of one view.
#[derive(Clone)]
pub(crate) struct Outbox {
    id: u64,
    tx: Sender<WebViewEvent>,
    wake: Option<UiPoster>,
    posted: Arc<AtomicBool>,
}

impl Outbox {
    /// Queues `event` and wakes the UI thread (one job per batch).
    pub(crate) fn emit(&self, event: WebViewEvent) {
        if self.tx.send(event).is_err() {
            return;
        }
        let Some(wake) = &self.wake else {
            return;
        };
        if self.posted.swap(true, Ordering::AcqRel) {
            return;
        }
        let id = self.id;
        let posted = self.posted.clone();
        let sent = wake.post(move || {
            posted.store(false, Ordering::Release);
            drain(id);
        });
        if sent.is_err() {
            self.posted.store(false, Ordering::Release);
        }
    }
}

iron_thread_store::thread_store! {
    /// UI thread: the sink and receiver of every live view.
    static INBOX: RefCell<HashMap<u64, (Sink, Receiver<WebViewEvent>)>> =
        RefCell::new(HashMap::new());
}

/// Moves the queued events of view `id` into its sink (UI thread).
fn drain(id: u64) {
    let batch = INBOX.with(|inbox| {
        let inbox = inbox.borrow();
        inbox
            .get(&id)
            .map(|(sink, rx)| (sink.clone(), rx.try_iter().collect::<Vec<_>>()))
    });
    if let Some((sink, events)) = batch {
        for event in events {
            sink.emit(event);
        }
    }
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static GTK: OnceLock<Result<(), String>> = OnceLock::new();

/// Starts the GTK thread once and waits for `gtk::init`. `x11` restricts GDK
/// to X11 (needed to embed in an X11 parent); it only counts the first time.
fn ensure_gtk(x11: bool) -> Result<(), WebViewError> {
    let started = GTK.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        // A counted thread of the conductor.
        let spawned = iron_engine_runtime::conductor::spawn_dedicated("iron-webkit", move || {
            engine::run_gtk_thread(x11, tx)
        });
        match spawned {
            Ok(_) => rx
                .recv()
                .unwrap_or_else(|_| Err("the GTK thread stopped".to_owned())),
            Err(error) => Err(format!("cannot start the GTK thread: {error}")),
        }
    });
    started
        .clone()
        .map_err(|e| WebViewError::Os(format!("GTK: {e}")))
}

/// Runs `f` on the GTK thread, in order with the previous calls.
fn on_gtk(f: impl FnOnce() + Send + 'static) {
    glib::MainContext::default().invoke(f);
}

pub(crate) struct WebKitBackend {
    id: u64,
    closed: bool,
}

impl WebKitBackend {
    pub(crate) fn create(
        sink: Sink,
        policy: &WebViewPolicy,
        spec: Spec,
    ) -> Result<Self, WebViewError> {
        let x11 = matches!(spec, Spec::Embedded { parent: Some(_) });
        ensure_gtk(x11)?;
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        INBOX.with(|inbox| inbox.borrow_mut().insert(id, (sink, rx)));
        let outbox = Outbox {
            id,
            tx,
            wake: current_ui_poster(),
            posted: Arc::new(AtomicBool::new(false)),
        };
        let policy = policy.clone();
        on_gtk(move || engine::create(id, spec, policy, outbox));
        Ok(Self { id, closed: false })
    }

    fn send(&self, cmd: Cmd) {
        if self.closed {
            return;
        }
        let id = self.id;
        on_gtk(move || engine::command(id, cmd));
    }
}

impl Backend for WebKitBackend {
    fn navigate(&mut self, url: &str) {
        self.send(Cmd::Navigate(url.to_owned()));
    }
    fn navigate_to_string(&mut self, html: &str) {
        self.send(Cmd::Html(html.to_owned()));
    }
    fn go_back(&mut self) {
        self.send(Cmd::Back);
    }
    fn go_forward(&mut self) {
        self.send(Cmd::Forward);
    }
    fn reload(&mut self) {
        self.send(Cmd::Reload);
    }
    fn stop(&mut self) {
        self.send(Cmd::Stop);
    }
    fn place(&mut self, placement: Placement) {
        self.send(Cmd::Place(placement));
    }
    fn set_visible(&mut self, visible: bool) {
        self.send(Cmd::Visible(visible));
    }
    fn post_message(&mut self, json: &str) {
        self.send(Cmd::Post(json.to_owned()));
    }
    fn apply_policy(&mut self, policy: &WebViewPolicy) {
        self.send(Cmd::Policy(Box::new(policy.clone())));
    }
    fn close(&mut self) {
        if self.closed {
            return;
        }
        self.send(Cmd::Close);
        self.closed = true;
        INBOX.with(|inbox| inbox.borrow_mut().remove(&self.id));
    }
}

impl Drop for WebKitBackend {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_webview_core::{BlockReason, NavigationDecision, SinkTarget};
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

    /// Drains (no host to wake us in a test) until `found` or 30 s.
    fn wait_for(id: u64, recorder: &Recorder, found: impl Fn(&WebViewEvent) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(30) {
            drain(id);
            if recorder.events.borrow().iter().any(&found) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// Live round trip through WebKitGTK: load, bridge both ways (and the
    /// isolation of the WebKit handler), blocked navigation. Needs a display,
    /// `libwebkitgtk-6.0` and network: `cargo test -p iron-webview-linux -- --ignored`.
    #[test]
    #[ignore = "needs a display, WebKitGTK 6.0 and network access"]
    fn live_bridge_and_policy() {
        let mut policy = WebViewPolicy::allow_only(["https://example.com"]);
        policy.bridge_origins = vec!["https://example.com".to_owned()];
        let recorder = Rc::new(Recorder {
            policy: policy.clone(),
            events: RefCell::new(Vec::new()),
        });
        let sink = Sink::new(recorder.clone());
        let created = WebKitBackend::create(
            sink,
            &policy,
            Spec::Window {
                title: "test".to_owned(),
                width: 640,
                height: 480,
            },
        );
        assert!(created.is_ok(), "GTK did not start");
        let Ok(mut backend) = created else {
            return;
        };
        let id = backend.id;
        assert!(wait_for(id, &recorder, |e| *e == WebViewEvent::Ready));
        backend.navigate("https://example.com/");
        assert!(wait_for(id, &recorder, |e| matches!(
            e,
            WebViewEvent::Loaded { success: true, .. }
        )));
        assert!(wait_for(id, &recorder, |e| matches!(
            e,
            WebViewEvent::TitleChanged(t) if t.contains("Example")
        )));

        backend.send(Cmd::Eval(
            "window.chrome.webview.addEventListener('message', function (e) { \
               window.chrome.webview.postMessage({ echo: e.data, \
                 handler: typeof (window.webkit && window.webkit.messageHandlers \
                   && window.webkit.messageHandlers.ironBridge) }); });"
                .to_owned(),
        ));
        backend.post_message(r#"{"x":"a\"b"}"#);
        let expected = r#"{"echo":{"x":"a\"b"},"handler":"undefined"}"#;
        assert!(
            wait_for(id, &recorder, |e| matches!(
                e,
                WebViewEvent::Message { origin, body }
                    if origin == "https://example.com" && body == expected
            )),
            "events: {:?}",
            recorder.events.borrow()
        );

        backend.send(Cmd::Eval(
            "location.href = 'https://www.iana.org/';".to_owned(),
        ));
        assert!(wait_for(id, &recorder, |e| matches!(
            e,
            WebViewEvent::NavigationBlocked { url, reason: BlockReason::NotAllowed }
                if url.starts_with("https://www.iana.org")
        )));
        backend.close();
    }
}
