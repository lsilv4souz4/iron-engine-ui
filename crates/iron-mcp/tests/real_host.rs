#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The MCP server on the real window host (`WinitApp`), not a fake one.
//! A wait (`wait_for_idle`, `wait_for`) counts frames. Now the host
//! does not publish the semantic tree again for a frame in which nothing
//! changed, and the server took that publication as its frame clock: on a
//! still screen the wait never saw a frame, never answered, and the app took
//! no other request (every desktop script stopped at its first wait).

// The window host's scene needs a GPU device in the browser.
#![cfg(not(target_arch = "wasm32"))]

use iron_components::security::SecurityProfile;
use iron_components::widgets::{ButtonVariant, Md3Button};
use iron_host_winit::WinitApp;
use iron_mcp::{AppHooks, McpConfig};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const W: u32 = 400;
const H: u32 = 300;

struct Session {
    app: WinitApp,
    now: Instant,
}

impl Session {
    fn new() -> Self {
        Self::with(|app| app)
    }

    /// The session on an app `prepare` changed first.
    fn with(prepare: impl FnOnce(WinitApp) -> WinitApp) -> Self {
        let profile = SecurityProfile {
            mcp_allowed: true,
            ..SecurityProfile::default()
        };
        let config = McpConfig::from_profile(&profile)
            .unwrap()
            .with_all_tools()
            .with_confirmation(false);
        let app = prepare(
            WinitApp::new("MCP test", W, H)
                .with_root(Md3Button::new("Save", ButtonVariant::Filled)),
        );
        let mut session = Self {
            app: iron_mcp::install(app, config, AppHooks::default()),
            now: Instant::now(),
        };
        // The first frames settle the button's entrance; then nothing moves.
        session.frames(30);
        session
    }

    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.now += Duration::from_millis(16);
            self.app.drain_pending_tasks();
            self.app.step_frame_with_now(self.now);
            assert!(self.app.build_main_scene(W, H));
        }
    }

    /// Sends `tool` and drives up to `limit` frames for its answer.
    fn call(&mut self, tool: &str, arguments: &str, limit: u32) -> Option<String> {
        let answer = Arc::new(Mutex::new(None));
        let slot = answer.clone();
        let text = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"{tool}\",\"arguments\":{arguments}}}}}"
        );
        assert!(iron_mcp::submit(
            &self.app.main_handle(),
            text,
            move |reply| {
                *slot.lock().unwrap() = Some(reply);
            }
        ));
        for _ in 0..limit {
            self.frames(1);
            if let Some(reply) = answer.lock().unwrap().take() {
                return Some(reply);
            }
        }
        None
    }
}

#[test]
fn a_wait_on_a_still_screen_answers() {
    let mut session = Session::new();
    let settled = session.call("wait_for_idle", "{}", 60);
    let settled = settled.expect("wait_for_idle answered within 60 frames");
    assert!(settled.contains("settled after"), "{settled}");
    // A wait for something already true answers too, and the next request
    // is taken: nothing stays queued behind a starved wait.
    let found = session
        .call("wait_for", "{\"label\":\"Save\"}", 60)
        .expect("wait_for answered");
    assert!(!found.contains("\"isError\":true"), "{found}");
    let value = session
        .call("read_value", "{\"label\":\"Save\"}", 60)
        .expect("the next request answered");
    assert!(!value.contains("\"error\""), "{value}");
}

/// A wait asks the host for its frames on the display's clock. With
/// an immediate redraw per frame, a wait on a still screen spun the loop at
/// about 2,000 frames a second (no paint, no present, nothing to pace it).
#[test]
fn a_wait_asks_for_paced_frames() {
    let mut session = Session::new();
    assert!(!session.app.paced_frame_pending());
    let text = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"wait_for_idle\",\"arguments\":{}}}".to_owned();
    assert!(iron_mcp::submit(&session.app.main_handle(), text, |_| {}));
    session.app.drain_pending_tasks();
    assert!(
        session.app.paced_frame_pending(),
        "the wait asked for a frame on the clock"
    );
    session.frames(1);
    assert!(!session.app.paced_frame_pending(), "the frame answered it");
    // The server takes the frame in the job that frame posted. That job
    // only checked a wait: it changed nothing and asks for no redraw (the
    // drain of any other job does, and the loop spun on it).
    session.app.redraw_invalidated = false;
    session.app.drain_pending_tasks();
    assert!(
        !session.app.redraw_invalidated,
        "a poll that only checked a wait asked for a redraw"
    );
    assert!(
        session.app.paced_frame_pending(),
        "and asks again for the next one while it waits"
    );
}

#[test]
fn a_wait_that_gives_up_on_a_still_screen_says_so_in_time() {
    let mut session = Session::new();
    // A label that never appears: the wait gives up after its frames (and
    // at least its 100 ms of real time), it does not hang.
    let started = Instant::now();
    let mut answer = None;
    for _ in 0..40 {
        if answer.is_none() {
            answer = session.call("wait_for", "{\"label\":\"Never\",\"max_frames\":5}", 20);
        }
    }
    let answer = answer.expect("wait_for gave up within its frames");
    assert!(answer.contains("gave up"), "{answer}");
    assert!(started.elapsed() < Duration::from_secs(30));
}

/// Another listener (a screen reader's mirror, the page host) keeps the tree
/// alive: frames with no change reuse it and publish nothing. The server,
/// turned on later, still gets the tree on its first frame, and a tool that
/// reads the tree answers.
#[test]
fn the_server_gets_the_tree_while_another_listener_keeps_it() {
    use iron_host_winit::web_bridge::SemanticsSwitch;
    let mirror = SemanticsSwitch::new();
    mirror.set(true);
    let mut session =
        Session::with(|app| app.with_semantics_observer(mirror.clone(), Box::new(|_, _| {})));
    let value = session
        .call("read_value", "{\"label\":\"Save\"}", 60)
        .expect("read_value answered");
    assert!(!value.contains("\"error\""), "{value}");
    assert!(!value.contains("\"isError\":true"), "{value}");
    let settled = session
        .call("wait_for_idle", "{}", 60)
        .expect("wait_for_idle answered");
    assert!(settled.contains("settled after"), "{settled}");
}

/// The session with telemetry attached (owners tracked).
fn telemetry_session() -> Session {
    Session::with(|app| {
        app.with_telemetry(iron_engine_core::core::telemetry::TelemetryRecorder::new(
            "test", "0",
        ))
    })
}

impl Session {
    /// Drives `steps` loop turns and draws a frame only when something
    /// asked for one (a redraw or a paced frame), as the real loop does.
    /// Returns the frames drawn.
    fn requested_frames(&mut self, steps: u32) -> u32 {
        let mut drawn = 0;
        for _ in 0..steps {
            self.now += Duration::from_millis(16);
            self.app.drain_pending_tasks();
            if self.app.paced_frame_pending() || self.app.redraw_invalidated {
                self.app.redraw_invalidated = false;
                self.app.step_frame_with_now(self.now);
                assert!(self.app.build_main_scene(W, H));
                drawn += 1;
            }
        }
        drawn
    }

    /// Rest frames of every page in the telemetry, and its JSON.
    fn rest_frames(&self) -> (u64, String) {
        let json = self.app.telemetry().unwrap().to_json_compact(None);
        let total = json
            .match_indices("\"rest_frames\":")
            .filter_map(|(at, key)| {
                let digits: String = json[at + key.len()..]
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                digits.parse::<u64>().ok()
            })
            .sum();
        (total, json)
    }
}

/// The frames the MCP server causes to answer a tool (the request,
/// its per-frame poll, a wait's paced frames) are instrumentation, not rest
/// frames of the app: a wait on a still page measured them as rest.
#[test]
fn the_servers_own_frames_are_not_rest_frames() {
    let mut session = telemetry_session();
    let reset = session
        .call("observe_control", "{\"reset_telemetry\":true}", 60)
        .expect("reset answered");
    assert!(!reset.contains("\"isError\":true"), "{reset}");
    let answer = Arc::new(Mutex::new(None));
    let slot = answer.clone();
    let text = "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"wait_for_idle\",\"arguments\":{\"quiet_frames\":10}}}".to_owned();
    assert!(iron_mcp::submit(
        &session.app.main_handle(),
        text,
        move |r| {
            *slot.lock().unwrap() = Some(r);
        }
    ));
    let drawn = session.requested_frames(120);
    let reply = answer.lock().unwrap().take().expect("the wait answered");
    assert!(reply.contains("settled after"), "{reply}");
    assert!(drawn >= 10, "the wait drew its frames: {drawn}");
    let (rest, json) = session.rest_frames();
    assert_eq!(rest, 0, "{drawn} frames drawn; telemetry: {json}");
}

impl Session {
    /// [`call`](Self::call), drawing only the frames something asked for.
    fn ask(&mut self, tool: &str, arguments: &str) -> String {
        let answer = Arc::new(Mutex::new(None));
        let slot = answer.clone();
        let text = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{{\"name\":\"{tool}\",\"arguments\":{arguments}}}}}"
        );
        assert!(iron_mcp::submit(&self.app.main_handle(), text, move |r| {
            *slot.lock().unwrap() = Some(r);
        }));
        for _ in 0..60 {
            self.requested_frames(1);
            if let Some(reply) = answer.lock().unwrap().take() {
                return reply;
            }
        }
        format!("{tool} did not answer")
    }
}

/// `inspect_idle` names the owners of the rest frames of its
/// interval, the same names as the telemetry's `pages[].rest_owners`.
#[test]
fn inspect_idle_names_the_owners_of_rest_frames() {
    let mut session = telemetry_session();
    session.requested_frames(10);
    let started = session.ask("inspect_idle", "{\"action\":\"start\"}");
    assert!(started.contains("idle check started"), "{started}");
    session.requested_frames(30);
    let still = session.ask("inspect_idle", "{\"action\":\"stop\"}");
    assert!(still.contains("rest frames since start: none"), "{still}");
    session.ask("inspect_idle", "{\"action\":\"start\"}");
    // A job of the app that asks for a frame: a rest frame with an owner.
    let _posted = session.app.main_handle().post(|cx| cx.request_redraw());
    session.requested_frames(5);
    let woke = session.ask("inspect_idle", "{\"action\":\"stop\"}");
    assert!(
        woke.contains("rest frames since start, by owner: job:") && woke.contains("real_host.rs:"),
        "{woke}"
    );
}

/// A leaf that takes only the full `Click` (an image with a tap handler):
/// the press and the release pass through it. It logs what reaches it.
#[derive(Debug)]
struct ClickOnly {
    id: iron_engine_core::core::widget::WidgetId,
    seen: std::rc::Rc<std::cell::RefCell<Vec<&'static str>>>,
}

impl iron_engine_core::core::widget::Widget for ClickOnly {
    fn id(&self) -> iron_engine_core::core::widget::WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut iron_engine_core::layout::LayoutEngine,
        ctx: &iron_engine_core::css::values::CssContext,
    ) -> iron_engine_core::layout::NodeId {
        use iron_engine_core::css::values::CssValue;
        let style = iron_engine_core::css::flexbox::FlexDivStyle::col()
            .with_width(CssValue::Dp(200.0))
            .with_height(CssValue::Dp(100.0));
        engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node())
    }
    fn render(
        &self,
        _: iron_engine_core::layout::LayoutRect,
        _: iron_engine_core::layout::LayoutRect,
        _: &iron_engine_core::core::theme::ThemeManager,
        _: &mut Vec<iron_engine_core::scene::instance::GpuPrimitiveInstance>,
    ) {
    }
    fn handle_event(
        &mut self,
        event: &iron_engine_core::js::events::DomEvent,
        _: iron_engine_core::layout::LayoutRect,
    ) -> iron_engine_core::core::widget::EventResponse {
        use iron_engine_core::core::widget::EventResponse;
        use iron_engine_core::js::events::DomEventKind;
        match event.kind {
            DomEventKind::PointerDown { .. } => self.seen.borrow_mut().push("down"),
            DomEventKind::PointerUp { .. } => self.seen.borrow_mut().push("up"),
            DomEventKind::Click => {
                self.seen.borrow_mut().push("click");
                return EventResponse::Consumed;
            }
            _ => {}
        }
        EventResponse::Ignored
    }
}

/// A realistic click (`pointer` at a point, which `click` with
/// `realistic` also runs) on a widget that takes only `Click` goes the real
/// host's way: press (nobody takes it), release, `Click` on the pressed
/// widget. It used to answer "nothing took the Primary button" after the
/// press and leave the button down.
#[test]
fn a_realistic_click_releases_and_clicks_what_ignores_the_press() {
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let leaf = ClickOnly {
        id: iron_engine_core::core::widget::WidgetId::from_key("click-only"),
        seen: seen.clone(),
    };
    let mut session = Session::with(|app| app.with_root(leaf));
    let reply = session
        .call("pointer", "{\"x\":100,\"y\":50}", 60)
        .expect("the click answered");
    assert!(!reply.contains("\"isError\":true"), "{reply}");
    assert_eq!(*seen.borrow(), ["down", "up", "click"], "{reply}");
    // The button is up: a second click is a whole click again.
    seen.borrow_mut().clear();
    let reply = session
        .call("pointer", "{\"x\":100,\"y\":50}", 60)
        .expect("the second click answered");
    assert!(!reply.contains("\"isError\":true"), "{reply}");
    assert_eq!(*seen.borrow(), ["down", "up", "click"]);
}

/// `lifecycle` `close` runs the main window's close path: the app's close
/// handler decides, as with the title bar's button.
#[test]
fn a_close_request_asks_the_close_handler_and_exits_when_nothing_keeps_the_window() {
    use iron_engine_core::core::conductor::CloseDecision;
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = asked.clone();
    let mut kept = Session::with(move |app| {
        app.with_on_close_requested(move |_| {
            seen.set(seen.get() + 1);
            CloseDecision::Cancel
        })
    });
    let reply = kept
        .call("lifecycle", "{\"action\":\"close\"}", 60)
        .expect("the close answered");
    assert!(!reply.contains("\"isError\":true"), "{reply}");
    assert!(reply.contains("answered Cancel"), "{reply}");
    assert_eq!(asked.get(), 1, "the handler was asked once");
    assert!(!kept.app.exit_requested(), "a vetoed close does not exit");

    let mut closing = Session::new();
    let reply = closing
        .call("lifecycle", "{\"action\":\"close\"}", 60)
        .expect("the close answered");
    assert!(reply.contains("the app exits"), "{reply}");
    assert!(closing.app.exit_requested());
}

/// The traits of the focused field, as the platform's keyboard receives
/// them, are readable through the server; the text never is.
#[test]
fn read_text_input_reports_the_focused_field_and_never_its_text() {
    use iron_components::widgets::Md3TextField;
    use iron_engine_core::core::widget::FlexContainer;
    let mut session = Session::with(|app| {
        app.with_root(
            FlexContainer::col()
                .with_child(Md3TextField::new("Name").with_value("Maria".to_owned()))
                .with_child(Md3TextField::new("Password").with_password(true)),
        )
    });
    let idle = session
        .call("read_text_input", "{}", 10)
        .expect("read_text_input answered");
    assert!(idle.contains("\\\"focused\\\":false"), "{idle}");

    let focused = session.call("focus", "{\"label\":\"Password\"}", 10);
    assert!(focused.is_some_and(|r| !r.contains("\"isError\":true")));
    session.frames(2);
    let secret = session
        .call("read_text_input", "{}", 10)
        .expect("read_text_input answered");
    assert!(secret.contains("\\\"focused\\\":true"), "{secret}");
    assert!(
        secret.contains("\\\"keyboard\\\":\\\"password\\\""),
        "{secret}"
    );
    assert!(secret.contains("\\\"secret\\\":true"), "{secret}");
    assert!(secret.contains("\\\"caret\\\":{"), "{secret}");

    let focused = session.call("focus", "{\"label\":\"Name\"}", 10);
    assert!(focused.is_some_and(|r| !r.contains("\"isError\":true")));
    session.frames(2);
    let plain = session
        .call("read_text_input", "{}", 10)
        .expect("read_text_input answered");
    assert!(plain.contains("\\\"keyboard\\\":\\\"text\\\""), "{plain}");
    assert!(plain.contains("\\\"secret\\\":false"), "{plain}");
    assert!(plain.contains("\\\"autofill\\\":null"), "{plain}");
    assert!(
        !plain.contains("Maria"),
        "the text is not reported: {plain}"
    );
}

/// What a component asked for is readable right after the action, without a
/// device: the kind, and what became of each channel.
#[test]
fn read_feedback_lists_what_the_app_asked_for() {
    use iron_engine_core::core::feedback::{request_feedback, FeedbackKind};
    let mut session = Session::new();
    let empty = session
        .call("read_feedback", "{}", 10)
        .expect("read_feedback answered");
    assert!(empty.contains("\\\"total\\\":0"), "{empty}");
    assert!(empty.contains("\\\"records\\\":[]"), "{empty}");
    assert!(empty.contains("\\\"haptics\\\":true"), "{empty}");
    assert!(empty.contains("\\\"sounds\\\":false"), "{empty}");

    // As a pressed component would, on the UI thread.
    request_feedback(FeedbackKind::Tap);
    request_feedback(FeedbackKind::Success);
    let asked = session
        .call("read_feedback", "{}", 10)
        .expect("read_feedback answered");
    assert!(asked.contains("\\\"total\\\":2"), "{asked}");
    assert!(asked.contains("\\\"kind\\\":\\\"tap\\\""), "{asked}");
    assert!(asked.contains("\\\"kind\\\":\\\"success\\\""), "{asked}");
    // Sounds are off by default: the app's settings, not the platform.
    assert!(asked.contains("\\\"sound\\\":\\\"disabled\\\""), "{asked}");

    let newer = session
        .call("read_feedback", "{\"since\":1}", 10)
        .expect("read_feedback answered");
    assert!(!newer.contains("\\\"kind\\\":\\\"tap\\\""), "{newer}");
    assert!(newer.contains("\\\"kind\\\":\\\"success\\\""), "{newer}");

    let bad = session
        .call("read_feedback", "{\"since\":\"x\"}", 10)
        .expect("read_feedback answered");
    assert!(
        bad.contains("\"isError\":true") || bad.contains("\"error\""),
        "{bad}"
    );
}
