//! What a manual tester does, through MCP. Real pointer clicks,
//! keys with every modifier, wheel, touch, input method, paste, dropped
//! files, system back, waiting for the app to settle, pixels, faults,
//! richer conditions, baselines on disk and recording a session.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::security::SecurityProfile;
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibilityTree, AccessibleNode};
use iron_engine_core::core::user_input::UserInput;
use iron_engine_core::core::widget::WidgetId;
use iron_engine_core::layout::engine::LayoutRect;
use iron_mcp::json::Json;
use iron_mcp::server::McpCaptureError;
use iron_mcp::{
    AppHooks, BackGesture, FileInput, KeyModifiers, McpConfig, McpError, McpHost, McpServer,
    PointerButton, PointerInput, TouchPhase,
};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct FakeHost {
    /// Everything injected, in order, as text.
    log: Vec<String>,
    clipboard: String,
    animating_frames: u32,
    back_open: bool,
    /// 4x2 window.
    pixels: Vec<u8>,
    recording: bool,
    /// Wheel steps the content still scrolls (then it is at its end).
    wheel_room: u32,
    /// Node clipped by its scroll area: it refuses a click until revealed.
    clipped: Option<u64>,
    /// Nothing can scroll the clipped node into view.
    stuck: bool,
    /// The focused text field as handed to the platform, when reported.
    text_input: Option<Option<iron_engine_core::core::host_bridge::ImeState>>,
    /// The feedback the app asked for, when the host has the service.
    feedback: Option<iron_mcp::server::FeedbackReport>,
}

impl McpHost for FakeHost {
    fn text_input_state(
        &mut self,
    ) -> Option<Option<iron_engine_core::core::host_bridge::ImeState>> {
        self.text_input
    }
    fn feedback_report(&mut self, since: u64) -> Option<iron_mcp::server::FeedbackReport> {
        self.feedback.clone().map(|mut report| {
            report.records.retain(|record| record.seq > since);
            report
        })
    }
    fn dispatch_action(
        &mut self,
        action: &iron_engine_core::core::accessibility::SemanticAction,
    ) -> bool {
        self.log.push(format!("action {action:?}"));
        !matches!(action, iron_engine_core::core::accessibility::SemanticAction::Click(id) | iron_engine_core::core::accessibility::SemanticAction::Focus(id) if Some(id.0) == self.clipped)
    }
    fn inject_key(&mut self, code: u32, ctrl: bool) -> bool {
        self.log.push(format!("key {code} ctrl={ctrl}"));
        if code == 86 && ctrl {
            let text = self.clipboard.clone();
            self.log.push(format!("pasted {text}"));
        }
        true
    }
    fn inject_text(&mut self, text: String) -> bool {
        self.log.push(format!("text {text}"));
        true
    }
    fn request_frame(&mut self) {}
    fn theme_json(&self) -> Json {
        Json::Null
    }
    fn capture_rgba(&mut self) -> Result<(u32, u32, Vec<u8>), McpCaptureError> {
        if self.pixels.is_empty() {
            // Pixel (1, 0) is red, pixel (3, 1) is semi-transparent blue.
            self.pixels = (0..8)
                .flat_map(|i| match i {
                    1 => [255, 0, 0, 255],
                    7 => [0, 0, 255, 128],
                    _ => [0; 4],
                })
                .collect();
        }
        Ok((4, 2, self.pixels.clone()))
    }
    fn telemetry_json(&self) -> Option<String> {
        None
    }
    fn inject_pointer(&mut self, input: PointerInput, x: f32, y: f32) -> bool {
        self.log.push(format!("pointer {input:?} {x},{y}"));
        true
    }
    fn inject_pointer_button(
        &mut self,
        input: PointerInput,
        button: PointerButton,
        x: f32,
        y: f32,
    ) -> bool {
        self.log
            .push(format!("pointer {input:?} {button:?} {x},{y}"));
        true
    }
    fn inject_key_with(&mut self, code: u32, mods: KeyModifiers) -> bool {
        self.log.push(format!(
            "key {code} shift={} ctrl={} alt={}",
            mods.shift, mods.ctrl, mods.alt
        ));
        true
    }
    fn inject_wheel(&mut self, x: f32, y: f32, dy: f32) -> bool {
        self.log.push(format!("wheel {x},{y} 0,{dy}"));
        let room = self.wheel_room > 0;
        self.wheel_room = self.wheel_room.saturating_sub(1);
        room
    }
    fn inject_wheel_xy(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> bool {
        self.log.push(format!("wheel {x},{y} {dx},{dy}"));
        true
    }
    fn inject_preedit(&mut self, text: String, cursor: Option<(usize, usize)>) -> bool {
        self.log.push(format!("preedit {text} {cursor:?}"));
        true
    }
    fn inject_touch(&mut self, finger: u64, phase: TouchPhase, x: f32, y: f32) -> bool {
        self.log.push(format!("touch {finger} {phase:?} {x},{y}"));
        true
    }
    fn stash_file(&mut self, name: &str, bytes: Vec<u8>) -> Result<String, String> {
        self.log.push(format!("stash {name} {}", bytes.len()));
        Ok(format!("web-drop://1/{name}"))
    }
    fn inject_file(&mut self, input: FileInput, x: f32, y: f32) -> bool {
        self.log.push(format!("file {input:?} {x},{y}"));
        true
    }
    fn system_back(&mut self, gesture: BackGesture) -> Result<bool, String> {
        self.log.push(format!("back {gesture:?}"));
        Ok(std::mem::take(&mut self.back_open))
    }
    fn is_animating(&self) -> Option<bool> {
        Some(self.animating_frames > 0)
    }
    fn clipboard_text(&mut self) -> Result<String, String> {
        Ok(self.clipboard.clone())
    }
    fn set_clipboard_text(&mut self, text: &str) -> Result<(), String> {
        self.log.push(format!("clipboard {text}"));
        self.clipboard = text.to_owned();
        Ok(())
    }
    fn set_input_recording(&mut self, on: bool) -> bool {
        self.recording = on;
        true
    }
    fn reveal(&mut self, id: WidgetId) -> bool {
        self.log.push(format!("reveal {}", id.0));
        if self.stuck {
            return false;
        }
        if self.clipped == Some(id.0) {
            self.clipped = None;
        }
        true
    }
}

fn node(id: u64, role: AccessibilityRole, label: &str, x: f32) -> AccessibleNode {
    AccessibleNode::new(WidgetId(id), role, LayoutRect::new(x, 0.0, 10.0, 10.0)).with_label(label)
}

fn tree() -> AccessibilityTree {
    let mut t = AccessibilityTree::new();
    t.insert_node(
        AccessibleNode::new(
            WidgetId(1),
            AccessibilityRole::Window,
            LayoutRect::new(0.0, 0.0, 1000.0, 600.0),
        )
        .with_label("App"),
        None,
    );
    t.insert_node(
        node(2, AccessibilityRole::Button, "Save", 0.0).with_focusable(true),
        Some(WidgetId(1)),
    );
    let mut tab = node(3, AccessibilityRole::Tab, "Colors", 20.0);
    tab.selected = Some(true);
    t.insert_node(tab, Some(WidgetId(1)));
    let mut tab = node(4, AccessibilityRole::Tab, "Fonts", 40.0);
    tab.selected = Some(false);
    t.insert_node(tab, Some(WidgetId(1)));
    let mut menu = node(5, AccessibilityRole::Button, "More", 60.0)
        .with_description(Some("Little slack in the transition".to_owned()));
    menu.expanded = Some(false);
    t.insert_node(menu, Some(WidgetId(1)));
    let mut field = node(6, AccessibilityRole::TextField, "Email", 80.0).with_value("a@b");
    field.is_invalid = true;
    t.insert_node(field, Some(WidgetId(1)));
    t.insert_node(
        node(7, AccessibilityRole::TextField, "Password", 100.0)
            .with_value("x")
            .with_password(true)
            .with_focusable(true),
        Some(WidgetId(1)),
    );
    t
}

struct Client {
    server: McpServer,
    host: FakeHost,
    tree: AccessibilityTree,
    replies: Rc<RefCell<Vec<String>>>,
    next: u64,
}

impl Client {
    fn new(config: McpConfig) -> Self {
        Self {
            server: McpServer::new(config, AppHooks::default()),
            host: FakeHost::default(),
            tree: tree(),
            replies: Rc::default(),
            next: 1,
        }
    }
    fn send(&mut self, method: &str, params: Json) {
        let text = Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::Number(self.next as f64)),
            ("method", Json::str(method)),
            ("params", params),
        ])
        .to_text();
        self.next += 1;
        let replies = self.replies.clone();
        self.server.handle_text(
            &mut self.host,
            &text,
            Box::new(move |r| replies.borrow_mut().push(r)),
        );
    }
    fn frame(&mut self) {
        self.host.animating_frames = self.host.animating_frames.saturating_sub(1);
        self.server.on_frame(&self.tree);
        self.server.process_pending(&mut self.host);
    }
    fn call_within(&mut self, tool: &str, args: Json, frames: usize) -> Json {
        self.send(
            "tools/call",
            Json::object([("name", Json::str(tool)), ("arguments", args)]),
        );
        for _ in 0..frames {
            if !self.replies.borrow().is_empty() {
                break;
            }
            self.frame();
        }
        let text = self.replies.borrow_mut().pop().unwrap_or_default();
        Json::parse(&text).unwrap_or(Json::Null)
    }
    fn call(&mut self, tool: &str, args: Json) -> Json {
        self.call_within(tool, args, 1)
    }
    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.host.log)
    }
}

fn text(reply: &Json) -> String {
    reply
        .get("result")
        .and_then(|r| r.get("content"))
        .and_then(Json::as_array)
        .and_then(|c| {
            c.iter()
                .rev()
                .find_map(|c| c.get("text").and_then(Json::as_str))
        })
        .unwrap_or_default()
        .to_owned()
}

fn is_error(reply: &Json) -> bool {
    reply
        .get("result")
        .and_then(|r| r.get("isError"))
        .and_then(Json::as_bool)
        .unwrap_or(true)
}

fn args(pairs: &[(&str, Json)]) -> Json {
    Json::object(pairs.iter().cloned())
}

fn n(v: f64) -> Json {
    Json::Number(v)
}

fn dev() -> Result<McpConfig, McpError> {
    let profile = SecurityProfile {
        mcp_allowed: true,
        ..SecurityProfile::default()
    };
    Ok(McpConfig::development(&profile)?.with_rate_limit(None))
}

#[test]
fn new_tools_are_listed_with_scopes_and_schemas() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.send("tools/list", Json::Null);
    let reply = c.replies.borrow_mut().pop().unwrap_or_default();
    for tool in [
        "pointer",
        "wheel",
        "touch",
        "ime",
        "paste",
        "drop_files",
        "system_back",
        "wait_for_idle",
        "read_pixel",
        "read_faults",
        "record",
    ] {
        assert!(reply.contains(&format!("\"name\":\"{tool}\"")), "{tool}");
        assert!(iron_mcp::auth::tool_scope(tool).is_some(), "{tool}");
    }
    // The read-only default keeps only the reading ones.
    let read_only = iron_mcp::read_only_tools();
    assert!(read_only.iter().any(|t| t == "wait_for_idle"));
    assert!(read_only.iter().any(|t| t == "read_faults"));
    assert!(!read_only.iter().any(|t| t == "pointer"));
    Ok(())
}

#[test]
fn pointer_clicks_for_real_with_any_button_and_count() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    // hold_ms 0: press and release in one frame (the default holds; see
    // a_realistic_click_holds_the_button_for_several_frames).
    let r = c.call(
        "pointer",
        args(&[("label", Json::str("Save")), ("hold_ms", n(0.0))]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(
        c.take_log(),
        [
            "pointer Move Primary 5,5",
            "pointer Press Primary 5,5",
            "pointer Release Primary 5,5"
        ]
    );
    let r = c.call(
        "pointer",
        args(&[
            ("x", n(30.0)),
            ("y", n(4.0)),
            ("button", Json::str("right")),
            ("count", n(2.0)),
        ]),
    );
    assert!(!is_error(&r));
    let log = c.take_log();
    assert_eq!(log.len(), 5);
    assert!(log.iter().skip(1).all(|l| l.contains("Secondary 30,4")));
    // Press and release alone, for long presses and custom drags.
    c.call(
        "pointer",
        args(&[("action", Json::str("press")), ("x", n(1.0)), ("y", n(1.0))]),
    );
    assert_eq!(
        c.take_log(),
        ["pointer Move Primary 1,1", "pointer Press Primary 1,1"]
    );
    let r = c.call(
        "pointer",
        args(&[
            ("button", Json::str("left-ish")),
            ("x", n(1.0)),
            ("y", n(1.0)),
        ]),
    );
    assert!(is_error(&r));
    Ok(())
}

#[test]
fn press_keys_takes_shift_and_alt() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    let r = c.call("press_keys", args(&[("keys", Json::str("Shift+Tab"))]));
    assert!(!is_error(&r), "{}", text(&r));
    let r = c.call("press_keys", args(&[("keys", Json::str("Ctrl+Shift+Z"))]));
    assert!(!is_error(&r));
    let r = c.call("press_keys", args(&[("keys", Json::str("Alt+F4"))]));
    assert!(!is_error(&r));
    // Plain chords keep the old path.
    c.call("press_keys", args(&[("keys", Json::str("Ctrl+S"))]));
    assert_eq!(
        c.take_log(),
        [
            "key 9 shift=true ctrl=false alt=false",
            "key 90 shift=true ctrl=true alt=false",
            "key 115 shift=false ctrl=false alt=true",
            "key 83 ctrl=true"
        ]
    );
    let r = c.call(
        "press_keys",
        args(&[("keys", Json::str("Ctrl+Alt+Delete"))]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(c.take_log(), ["key 46 shift=false ctrl=true alt=true"]);
    Ok(())
}

/// Audit 84, finding 1: the server read `Ctrl+A+B` as `Ctrl+B`, while the
/// core reader (and the command palette) refuse it. One reader now.
#[test]
fn press_keys_refuses_a_chord_with_two_keys() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    let r = c.call("press_keys", args(&[("keys", Json::str("Ctrl+A+B"))]));
    assert!(is_error(&r), "{}", text(&r));
    assert!(text(&r).contains("chord with two keys"), "{}", text(&r));
    assert!(c.take_log().is_empty());
    Ok(())
}

#[test]
fn wheel_ime_and_paste() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    let r = c.call(
        "wheel",
        args(&[("label", Json::str("Colors")), ("dx", n(-120.0))]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(c.take_log(), ["wheel 25,5 -120,0"]);
    assert!(is_error(
        &c.call("wheel", args(&[("x", n(1.0)), ("y", n(1.0))]))
    ));

    let r = c.call(
        "ime",
        args(&[
            ("label", Json::str("Email")),
            ("composition", Json::str("にほ")),
            ("commit", Json::str("日本")),
        ]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    let log = c.take_log();
    assert_eq!(
        log[1..],
        [
            "preedit にほ Some((6, 6))".to_owned(),
            "preedit  None".to_owned(),
            "text 日本".to_owned()
        ]
    );

    c.host.clipboard = "mine".to_owned();
    let r = c.call(
        "paste",
        args(&[
            ("label", Json::str("Email")),
            ("text", Json::str("snippet")),
        ]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    let log = c.take_log();
    assert!(log.contains(&"pasted snippet".to_owned()), "{log:?}");
    // The user's clipboard comes back.
    assert_eq!(c.host.clipboard, "mine");
    assert_eq!(log.last().map(String::as_str), Some("clipboard mine"));
    Ok(())
}

#[test]
fn touch_gestures_go_through_the_touch_path() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    let r = c.call("touch", args(&[("label", Json::str("Save"))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(c.take_log(), ["touch 1 Down 5,5", "touch 1 Up 5,5"]);
    let r = c.call(
        "touch",
        args(&[
            ("gesture", Json::str("swipe")),
            ("x", n(0.0)),
            ("y", n(100.0)),
            ("to", args(&[("x", n(0.0)), ("y", n(0.0))])),
            ("steps", n(4.0)),
        ]),
    );
    assert!(!is_error(&r));
    let log = c.take_log();
    assert_eq!(log.first().map(String::as_str), Some("touch 1 Down 0,100"));
    assert_eq!(log.len(), 6);
    assert_eq!(log.last().map(String::as_str), Some("touch 1 Up 0,0"));
    for (gesture, last) in [
        ("down", "Down"),
        ("move", "Move"),
        ("up", "Up"),
        ("cancel", "Cancel"),
    ] {
        c.call(
            "touch",
            args(&[
                ("gesture", Json::str(gesture)),
                ("finger", n(2.0)),
                ("x", n(1.0)),
                ("y", n(2.0)),
            ]),
        );
        assert_eq!(c.take_log(), [format!("touch 2 {last} 1,2")]);
    }
    Ok(())
}

#[test]
fn drop_files_hovers_then_drops_paths_and_web_bytes() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    let files = Json::Array(vec![
        args(&[("path", Json::str("C:/img/a.png"))]),
        // "olá" in base64.
        args(&[
            ("name", Json::str("b.txt")),
            ("base64", Json::str("b2zDoQ==")),
        ]),
    ]);
    let r = c.call(
        "drop_files",
        args(&[("label", Json::str("Save")), ("files", files)]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(
        c.take_log(),
        [
            "stash b.txt 4",
            "file Hover(\"C:/img/a.png\") 5,5",
            "file Hover(\"web-drop://1/b.txt\") 5,5",
            "file Drop(\"C:/img/a.png\") 5,5",
            "file Drop(\"web-drop://1/b.txt\") 5,5"
        ]
    );
    let r = c.call(
        "drop_files",
        args(&[
            ("x", n(1.0)),
            ("y", n(1.0)),
            (
                "files",
                Json::Array(vec![args(&[("path", Json::str("a"))])]),
            ),
            ("cancel", Json::Bool(true)),
        ]),
    );
    assert!(!is_error(&r));
    assert_eq!(c.take_log(), ["file Hover(\"a\") 1,1", "file Cancel 1,1"]);
    let bad = Json::Array(vec![args(&[
        ("name", Json::str("x")),
        ("base64", Json::str("@@")),
    ])]);
    assert!(is_error(&c.call(
        "drop_files",
        args(&[("x", n(1.0)), ("y", n(1.0)), ("files", bad)])
    )));
    Ok(())
}

#[test]
fn system_back_closes_or_says_nothing_was_open() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.host.back_open = true;
    let r = c.call("system_back", Json::Null);
    assert!(!is_error(&r));
    assert!(text(&r).contains("closed"), "{}", text(&r));
    let r = c.call("system_back", Json::Null);
    assert!(text(&r).contains("nothing"), "{}", text(&r));
    c.call("system_back", args(&[("progress", n(0.4))]));
    c.call("system_back", args(&[("cancel", Json::Bool(true))]));
    let log = c.take_log();
    assert_eq!(log[2..], ["back Progress(0.4)", "back Cancel"]);
    Ok(())
}

#[test]
fn wait_for_idle_waits_until_nothing_animates() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.host.animating_frames = 10;
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("wait_for_idle")),
            ("arguments", Json::Null),
        ]),
    );
    let mut frames = 0;
    while c.replies.borrow().is_empty() && frames < 50 {
        c.frame();
        frames += 1;
    }
    let reply =
        Json::parse(&c.replies.borrow_mut().pop().unwrap_or_default()).unwrap_or(Json::Null);
    assert!(!is_error(&reply), "{}", text(&reply));
    // 10 animated frames, then two quiet ones in a row.
    assert!((11..=13).contains(&frames), "{frames}");
    c.host.animating_frames = 1000;
    let r = c.call_within("wait_for_idle", args(&[("max_frames", n(5.0))]), 10);
    assert!(is_error(&r));
    assert!(text(&r).contains("still animating"), "{}", text(&r));
    Ok(())
}

/// The host calls back on every turn of its loop, and where nothing
/// holds the loop on the display hundreds of turns pass in a fraction of a
/// second. Without `max_frames`, a wait lasts its time too: `timeout_ms`
/// (or the default frames at 60 Hz), however fast the turns come.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn wait_for_idle_lasts_its_time_however_fast_the_frames_come() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.host.animating_frames = u32::MAX;
    let start = std::time::Instant::now();
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("wait_for_idle")),
            ("arguments", args(&[("timeout_ms", n(150.0))])),
        ]),
    );
    let mut frames = 0;
    while c.replies.borrow().is_empty() && frames < 1_000_000 {
        c.frame();
        frames += 1;
    }
    let r = Json::parse(&c.replies.borrow_mut().pop().unwrap_or_default()).unwrap_or(Json::Null);
    assert!(is_error(&r), "{}", text(&r));
    assert!(text(&r).contains("still animating"), "{}", text(&r));
    assert!(
        start.elapsed() >= std::time::Duration::from_millis(150),
        "gave up after {:?} and {frames} frames",
        start.elapsed()
    );
    assert!(frames > 9, "far more turns than 150 ms of frames: {frames}");
    Ok(())
}

#[test]
fn wait_for_and_assert_know_more_states() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    let ok = |c: &mut Client, a: Json| !is_error(&c.call("assert", a));
    assert!(ok(
        &mut c,
        args(&[
            ("label", Json::str("Colors")),
            ("state", Json::str("selected"))
        ])
    ));
    assert!(ok(
        &mut c,
        args(&[
            ("label", Json::str("Fonts")),
            ("state", Json::str("unselected"))
        ])
    ));
    assert!(!ok(
        &mut c,
        args(&[
            ("label", Json::str("Fonts")),
            ("state", Json::str("selected"))
        ])
    ));
    assert!(ok(
        &mut c,
        args(&[
            ("label", Json::str("More")),
            ("state", Json::str("collapsed"))
        ])
    ));
    assert!(!ok(
        &mut c,
        args(&[
            ("label", Json::str("More")),
            ("state", Json::str("expanded"))
        ])
    ));
    assert!(ok(
        &mut c,
        args(&[
            ("label", Json::str("Email")),
            ("state", Json::str("invalid"))
        ])
    ));
    assert!(ok(
        &mut c,
        args(&[
            ("label", Json::str("Email")),
            ("value_equals", Json::str("a@b"))
        ])
    ));
    assert!(!ok(
        &mut c,
        args(&[
            ("label", Json::str("Email")),
            ("value_equals", Json::str("a@"))
        ])
    ));
    // Role filter and counting.
    assert!(ok(
        &mut c,
        args(&[("role", Json::str("tab")), ("count", n(2.0))])
    ));
    let r = c.call(
        "assert",
        args(&[("role", Json::str("tab")), ("count", n(3.0))]),
    );
    assert!(is_error(&r));
    assert!(text(&r).contains("2"), "{}", text(&r));
    assert!(ok(
        &mut c,
        args(&[("role", Json::str("button")), ("label", Json::str("More"))])
    ));
    assert!(ok(
        &mut c,
        args(&[
            ("role", Json::str("slider")),
            ("state", Json::str("absent"))
        ])
    ));
    // Passwords are never compared.
    assert!(!ok(
        &mut c,
        args(&[
            ("label", Json::str("Password")),
            ("value_equals", Json::str("x"))
        ])
    ));
    Ok(())
}

#[test]
fn read_pixel_returns_colors_in_device_pixels() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    let r = c.call("read_pixel", args(&[("x", n(1.0)), ("y", n(0.0))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert!(text(&r).contains("#ff0000ff"), "{}", text(&r));
    let points = Json::Array(vec![
        args(&[("x", n(3.0)), ("y", n(1.0))]),
        args(&[("x", n(0.0)), ("y", n(0.0))]),
    ]);
    let r = c.call("read_pixel", args(&[("points", points)]));
    assert!(text(&r).contains("#0000ff80") && text(&r).contains("#00000000"));
    assert!(is_error(
        &c.call("read_pixel", args(&[("x", n(9.0)), ("y", n(0.0))]))
    ));
    Ok(())
}

#[test]
fn read_faults_shows_panics_and_page_errors() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    iron_engine_runtime::observe::record_fault(
        "js_error",
        "closure invoked recursively".to_owned(),
    );
    let r = c.call("read_faults", Json::Null);
    assert!(!is_error(&r));
    assert!(text(&r).contains("closure invoked recursively"));
    let r = c.call("read_logs", Json::Null);
    assert!(text(&r).contains("\"faults\""), "{}", text(&r));
    let r = c.call("read_faults", args(&[("expect_none", Json::Bool(true))]));
    assert!(is_error(&r), "faults exist: expect_none fails");
    // Kinds a test expects are left out.
    let r = c.call(
        "read_faults",
        args(&[
            ("expect_none", Json::Bool(true)),
            ("ignore", Json::Array(vec![Json::str("js_error")])),
        ]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert!(!text(&r).contains("closure"));
    let r = c.call("read_faults", args(&[("clear", Json::Bool(true))]));
    assert!(!is_error(&r));
    let r = c.call("read_faults", args(&[("expect_none", Json::Bool(true))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert!(!text(&c.call("read_faults", Json::Null)).contains("closure"));
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn baselines_survive_the_session_on_disk() -> Result<(), McpError> {
    let dir = std::env::temp_dir().join(format!("iron-mcp-baselines-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut c = Client::new(dev()?);
    c.server.set_baseline_dir(Some(dir.clone()));
    let r = c.call(
        "capture_screenshot",
        args(&[("baseline", Json::str("home"))]),
    );
    assert!(!is_error(&r));
    assert!(dir.join("home.png").is_file());
    // A new server (a new run) compares against the file.
    let mut c = Client::new(dev()?);
    c.server.set_baseline_dir(Some(dir.clone()));
    let r = c.call("capture_compare", args(&[("baseline", Json::str("home"))]));
    assert!(!is_error(&r), "{}", text(&r));
    c.host.pixels[0] = 200;
    let r = c.call("capture_compare", args(&[("baseline", Json::str("home"))]));
    assert!(is_error(&r));
    // Names cannot leave the folder.
    let r = c.call(
        "capture_screenshot",
        args(&[("baseline", Json::str("../x"))]),
    );
    assert!(is_error(&r));
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn development_keeps_baselines_in_target_by_default() -> Result<(), McpError> {
    let c = Client::new(dev()?);
    assert_eq!(
        c.server.baseline_dir(),
        Some(std::path::Path::new("target/mcp-baselines"))
    );
    let profile = SecurityProfile {
        mcp_allowed: true,
        ..SecurityProfile::default()
    };
    let shipped = Client::new(McpConfig::from_profile(&profile)?);
    assert_eq!(shipped.server.baseline_dir(), None);
    Ok(())
}

#[test]
fn recording_turns_user_input_and_agent_calls_into_a_script() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    let r = c.call("record", args(&[("action", Json::str("start"))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert!(c.host.recording);
    assert!(c.server.wants_semantics());
    // The tree of a user-driven frame names what the user clicks.
    c.server.on_frame(&c.tree);
    let user = [
        UserInput::PointerMove { x: 5.0, y: 5.0 },
        UserInput::PointerButton {
            pressed: true,
            button: 0,
            x: 5.0,
            y: 5.0,
        },
        // Browsers send a move of a pixel or none between press and release:
        // still a click (seen on the web gallery).
        UserInput::PointerMove { x: 5.0, y: 5.0 },
        UserInput::PointerMove { x: 5.5, y: 5.0 },
        UserInput::PointerButton {
            pressed: false,
            button: 0,
            x: 5.0,
            y: 5.0,
        },
        UserInput::Text("a".into()),
        UserInput::Text("b".into()),
        UserInput::Key {
            key_code: 9,
            shift: true,
            ctrl: false,
            alt: false,
        },
        UserInput::Wheel {
            x: 25.0,
            y: 5.0,
            dx: 0.0,
            dy: -40.0,
        },
        UserInput::Wheel {
            x: 25.0,
            y: 5.0,
            dx: 0.0,
            dy: -40.0,
        },
        // A drag on empty space keeps its points.
        UserInput::PointerButton {
            pressed: true,
            button: 0,
            x: 200.0,
            y: 200.0,
        },
        UserInput::PointerMove { x: 210.0, y: 200.0 },
        UserInput::PointerMove { x: 220.0, y: 200.0 },
        UserInput::PointerButton {
            pressed: false,
            button: 0,
            x: 220.0,
            y: 200.0,
        },
    ];
    for input in &user {
        c.server.record_user_input(input);
    }
    // An agent call in between is recorded too.
    c.call("focus", args(&[("label", Json::str("Save"))]));
    // Typing into the password field is never recorded.
    c.tree
        .nodes
        .entry(WidgetId(7))
        .and_modify(|n| n.is_focused = true);
    c.server.on_frame(&c.tree);
    c.server
        .record_user_input(&UserInput::Text("secret".into()));
    let r = c.call("record", args(&[("action", Json::str("stop"))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert!(!c.host.recording);
    let out = Json::parse(&text(&r)).unwrap_or(Json::Null);
    let steps = out
        .get("steps")
        .and_then(Json::as_array)
        .map(<[Json]>::to_vec)
        .unwrap_or_default();
    let tools: Vec<&str> = steps
        .iter()
        .filter_map(|s| s.get("tool").and_then(Json::as_str))
        .collect();
    assert_eq!(
        tools,
        [
            "pointer",
            "type",
            "press_keys",
            "wheel",
            "pointer",
            "pointer",
            "pointer",
            "pointer",
            "focus"
        ],
        "{steps:?}"
    );
    let first = steps[0].get("arguments").cloned().unwrap_or(Json::Null);
    assert_eq!(first.get("label").and_then(Json::as_str), Some("Save"));
    assert_eq!(
        steps[1]
            .get("arguments")
            .and_then(|a| a.get("text"))
            .and_then(Json::as_str),
        Some("ab")
    );
    assert_eq!(
        steps[2]
            .get("arguments")
            .and_then(|a| a.get("keys"))
            .and_then(Json::as_str),
        Some("Shift+Tab")
    );
    assert_eq!(
        steps[3]
            .get("arguments")
            .and_then(|a| a.get("dy"))
            .and_then(Json::as_f64),
        Some(-80.0)
    );
    assert!(!text(&r).contains("secret"));
    assert!(text(&r).contains("password"), "{}", text(&r));
    // The script replays.
    c.take_log();
    let r = c.call_within("run_script", args(&[("steps", Json::Array(steps))]), 20);
    assert!(!is_error(&r), "{}", text(&r));
    assert!(c.take_log().iter().any(|l| l == "text ab"));
    // Stopping twice or without starting is an error.
    assert!(is_error(
        &c.call("record", args(&[("action", Json::str("stop"))]))
    ));
    assert!(!c.server.wants_semantics());
    Ok(())
}

#[test]
fn input_outside_the_window_is_refused_instead_of_lost() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    // A node scrolled out of view: its center is above the window.
    c.tree
        .nodes
        .entry(WidgetId(2))
        .and_modify(|n| n.bounds = LayoutRect::new(0.0, -900.0, 10.0, 10.0));
    for tool in ["pointer", "touch", "wheel", "drop_files"] {
        // Each tool gets only the fields its schema has.
        let mut a = vec![("label", Json::str("Save"))];
        match tool {
            "wheel" => a.push(("dy", n(1.0))),
            "drop_files" => a.push((
                "files",
                Json::Array(vec![args(&[("path", Json::str("a"))])]),
            )),
            _ => {}
        }
        // It tries to scroll the node in first; nothing moves it here.
        let r = c.call_within(tool, args(&a), 100);
        assert!(is_error(&r), "{tool}");
        assert!(
            text(&r).contains("outside the window"),
            "{tool}: {}",
            text(&r)
        );
    }
    let r = c.call("pointer", args(&[("x", n(1200.0)), ("y", n(10.0))]));
    assert!(text(&r).contains("outside the window"));
    let log = c.take_log();
    assert!(
        log.iter().all(|l| l.starts_with("reveal")),
        "no input was sent: {log:?}"
    );
    Ok(())
}

#[test]
fn system_back_falls_back_to_the_apps_system_back_command() -> Result<(), McpError> {
    use iron_components::widgets::command_palette::{Command, CommandRegistry};
    let ran = Rc::new(std::cell::Cell::new(0));
    let r = ran.clone();
    let registry = CommandRegistry::new();
    let _ = registry
        .register(Command::new("system.back", "Back").with_on_run(move || r.set(r.get() + 1)));
    let hooks = AppHooks {
        commands: Some(registry),
        ..AppHooks::default()
    };
    let mut c = Client::new(dev()?);
    c.server = McpServer::new(dev()?, hooks);
    // A modal takes Back first: the app's command does not run.
    c.host.back_open = true;
    let reply = c.call("system_back", Json::Null);
    assert!(text(&reply).contains("closed"));
    assert_eq!(ran.get(), 0);
    // Nothing modal: the app's own Back (screen navigation) runs, as on Android.
    let reply = c.call("system_back", Json::Null);
    assert!(!is_error(&reply));
    assert!(text(&reply).contains("system.back"), "{}", text(&reply));
    assert_eq!(ran.get(), 1);
    Ok(())
}

#[test]
fn recording_turns_real_touches_into_taps_and_swipes() -> Result<(), McpError> {
    use iron_engine_core::core::user_input::UserTouch;
    let mut c = Client::new(dev()?);
    c.call("record", args(&[("action", Json::str("start"))]));
    c.server.on_frame(&c.tree);
    let touch = |phase, x, y| UserInput::Touch {
        finger: 3,
        phase,
        x,
        y,
    };
    for input in [
        // A tap on the button, with the jitter a finger has.
        touch(UserTouch::Down, 5.0, 5.0),
        touch(UserTouch::Move, 5.5, 5.0),
        touch(UserTouch::Up, 5.5, 5.0),
        // A swipe on empty space.
        touch(UserTouch::Down, 300.0, 400.0),
        touch(UserTouch::Move, 300.0, 300.0),
        touch(UserTouch::Move, 300.0, 200.0),
        touch(UserTouch::Up, 300.0, 200.0),
    ] {
        c.server.record_user_input(&input);
    }
    let r = c.call("record", args(&[("action", Json::str("stop"))]));
    let out = Json::parse(&text(&r)).unwrap_or(Json::Null);
    let steps = out
        .get("steps")
        .and_then(Json::as_array)
        .map(<[Json]>::to_vec)
        .unwrap_or_default();
    let shown: Vec<String> = steps
        .iter()
        .map(|s| {
            let a = s.get("arguments").cloned().unwrap_or(Json::Null);
            format!(
                "{} {} {}",
                s.get("tool").and_then(Json::as_str).unwrap_or_default(),
                a.get("gesture").and_then(Json::as_str).unwrap_or("tap"),
                a.get("label").and_then(Json::as_str).unwrap_or("-")
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            "touch tap Save",
            "touch down -",
            "touch move -",
            "touch move -",
            "touch up -"
        ],
        "{steps:?}"
    );
    Ok(())
}

#[test]
fn nodes_are_found_by_their_test_tag() -> Result<(), McpError> {
    iron_engine_core::core::test_tag::set_test_tag(WidgetId(2), "salvar");
    // A tag whose widget is gone from the screen is not found.
    iron_engine_core::core::test_tag::set_test_tag(WidgetId(77), "sumiu");
    let mut c = Client::new(dev()?);
    let r = c.call("click", args(&[("tag", Json::str("salvar"))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(c.take_log(), ["action Click(WidgetId(2))"]);
    let r = c.call("read_value", args(&[("tag", Json::str("salvar"))]));
    assert!(text(&r).contains("\"tag\":\"salvar\""), "{}", text(&r));
    assert!(!is_error(&c.call(
        "assert",
        args(&[
            ("tag", Json::str("salvar")),
            ("state", Json::str("present"))
        ])
    )));
    let r = c.call("assert", args(&[("tag", Json::str("sumiu"))]));
    assert!(is_error(&r));
    assert!(text(&r).contains("sumiu"), "{}", text(&r));
    assert!(!is_error(&c.call(
        "assert",
        args(&[("tag", Json::str("sumiu")), ("state", Json::str("absent"))])
    )));
    let r = c.call_within("pointer", args(&[("tag", Json::str("salvar"))]), 30);
    assert!(!is_error(&r), "{}", text(&r));
    Ok(())
}

#[test]
fn assert_perf_checks_frame_time_jank_and_memory_budgets() -> Result<(), McpError> {
    let observer = iron_engine_runtime::observe::global();
    let mut c = Client::new(dev()?);
    observer.set_enabled(false);
    let r = c.call("assert_perf", args(&[("max_frame_ms_p95", n(20.0))]));
    assert!(is_error(&r));
    assert!(text(&r).contains("observe_control"), "{}", text(&r));
    observer.set_enabled(true);
    observer.reset();
    for i in 0..40 {
        let start = f64::from(i) * 16.0;
        // Frame 39 is slow (40 ms).
        let len = if i == 39 { 40.0 } else { 8.0 };
        observer.frame(iron_engine_runtime::observe::FrameRecord {
            start_ms: start,
            end_ms: start + len,
            cpu_layout_ms: 1.0,
            cpu_paint_ms: 1.0,
            cpu_tick_ms: 1.0,
            submit_ms: None,
            present_ms: None,
            cause: "animation",
        });
    }
    observer.sample_process(700.0, None, Some(300 * 1024 * 1024), None);
    let ok = c.call(
        "assert_perf",
        args(&[("max_frame_ms_p95", n(20.0)), ("max_rss_mib", n(400.0))]),
    );
    assert!(!is_error(&ok), "{}", text(&ok));
    let r = c.call(
        "assert_perf",
        args(&[
            ("max_frame_ms_max", n(30.0)),
            ("max_rss_mib", n(1.0)),
            ("max_jank", n(0.0)),
        ]),
    );
    assert!(is_error(&r));
    let t = text(&r);
    assert!(
        t.contains("max_frame_ms_max") && t.contains("max_rss_mib"),
        "{t}"
    );
    // A budget the observer has no number for is an error, not a pass.
    let r = c.call("assert_perf", args(&[("max_gpu_mib", n(100.0))]));
    assert!(is_error(&r) && text(&r).contains("no gpu"), "{}", text(&r));
    assert!(is_error(&c.call("assert_perf", Json::Null)));
    observer.set_enabled(false);
    observer.reset();
    Ok(())
}

#[test]
fn input_on_a_node_out_of_view_scrolls_it_into_view_first() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.tree
        .nodes
        .entry(WidgetId(2))
        .and_modify(|n| n.bounds = LayoutRect::new(0.0, -900.0, 10.0, 10.0));
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("pointer")),
            ("arguments", args(&[("label", Json::str("Save"))])),
        ]),
    );
    // The app scrolls the node in after the reveal.
    c.frame();
    c.tree
        .nodes
        .entry(WidgetId(2))
        .and_modify(|n| n.bounds = LayoutRect::new(0.0, 100.0, 10.0, 10.0));
    for _ in 0..30 {
        if !c.replies.borrow().is_empty() {
            break;
        }
        c.frame();
    }
    let reply =
        Json::parse(&c.replies.borrow_mut().pop().unwrap_or_default()).unwrap_or(Json::Null);
    assert!(!is_error(&reply), "{}", text(&reply));
    let log = c.take_log();
    assert_eq!(log.first().map(String::as_str), Some("reveal 2"), "{log:?}");
    assert!(
        log.iter().any(|l| l == "pointer Press Primary 5,105"),
        "{log:?}"
    );
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn a_baseline_folder_that_cannot_be_written_keeps_the_baseline_in_memory() -> Result<(), McpError> {
    // A file where the folder should be: the folder cannot be created.
    let blocker = std::env::temp_dir().join(format!("iron-mcp-blocker-{}", std::process::id()));
    std::fs::write(&blocker, b"x").map_err(|e| McpError::Transport(e.to_string()))?;
    let mut c = Client::new(dev()?);
    c.server.set_baseline_dir(Some(blocker.join("sub")));
    let r = c.call(
        "capture_screenshot",
        args(&[("baseline", Json::str("tela"))]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert!(text(&r).contains("not saved"), "{}", text(&r));
    let r = c.call("capture_compare", args(&[("baseline", Json::str("tela"))]));
    assert!(!is_error(&r), "{}", text(&r));
    let _ = std::fs::remove_file(&blocker);
    Ok(())
}

#[test]
fn a_realistic_click_holds_the_button_for_several_frames() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("pointer")),
            ("arguments", args(&[("label", Json::str("Save"))])),
        ]),
    );
    let mut frames_until_release = 0;
    for frame in 1..=30 {
        c.frame();
        if c.host.log.iter().any(|l| l.starts_with("pointer Release")) {
            frames_until_release = frame;
            break;
        }
    }
    // 120 ms by default: several frames between the press and the release.
    assert!(
        frames_until_release >= 4,
        "{frames_until_release}: {:?}",
        c.host.log
    );
    assert!(!c.replies.borrow().is_empty(), "answered after the release");
    c.replies.borrow_mut().clear();
    // `click` with realistic: the same path, by label.
    c.take_log();
    let r = c.call_within(
        "click",
        args(&[
            ("label", Json::str("Save")),
            ("realistic", Json::Bool(true)),
        ]),
        30,
    );
    assert!(!is_error(&r), "{}", text(&r));
    let log = c.take_log();
    assert!(
        log.iter().any(|l| l.starts_with("pointer Press")),
        "{log:?}"
    );
    assert!(
        !log.iter().any(|l| l.starts_with("action Click")),
        "{log:?}"
    );
    Ok(())
}

#[test]
fn keys_type_their_text_like_a_keyboard() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.call("press_keys", args(&[("keys", Json::str("a"))]));
    c.call("press_keys", args(&[("keys", Json::str("Shift+B"))]));
    c.call("press_keys", args(&[("keys", Json::str("Space"))]));
    c.call("press_keys", args(&[("keys", Json::str("Ctrl+S"))]));
    let log = c.take_log();
    assert_eq!(
        log,
        [
            "key 65 ctrl=false",
            "text a",
            "key 66 shift=true ctrl=false alt=false",
            "text B",
            "key 32 ctrl=false",
            "text  ",
            "key 83 ctrl=true"
        ]
    );
    let r = c.call("type_keys", args(&[("text", Json::str("Oi 2"))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(
        c.take_log(),
        [
            "key 79 shift=true ctrl=false alt=false",
            "text O",
            "key 73 ctrl=false",
            "text i",
            "key 32 ctrl=false",
            "text  ",
            "key 50 ctrl=false",
            "text 2"
        ]
    );
    Ok(())
}

#[test]
fn text_input_state_is_reported_as_the_host_hands_it() -> Result<(), McpError> {
    use iron_engine_core::core::host_bridge::ImeState;
    use iron_engine_core::core::text_input::{
        AutofillHint, Capitalization, EnterAction, KeyboardKind, TextInputTraits,
    };
    let mut c = Client::new(dev()?);
    let r = c.call("read_text_input", Json::Null);
    assert!(is_error(&r), "a host that does not report it says so");
    assert!(
        text(&r).contains("does not report text input"),
        "{}",
        text(&r)
    );

    c.host.text_input = Some(None);
    let r = c.call("read_text_input", Json::Null);
    assert!(!is_error(&r), "{}", text(&r));
    let state = Json::parse(&text(&r)).unwrap_or(Json::Null);
    assert_eq!(state.get("focused").and_then(Json::as_bool), Some(false));

    c.host.text_input = Some(Some(ImeState {
        widget: WidgetId(7),
        caret: LayoutRect::new(10.0, 20.0, 1.0, 18.0),
        traits: TextInputTraits::new()
            .with_keyboard(KeyboardKind::Email)
            .with_autofill(AutofillHint::Email)
            .with_enter(EnterAction::Next)
            .with_capitalization(Capitalization::Words),
        tab_next: true,
        tab_prev: false,
    }));
    let r = c.call("read_text_input", Json::Null);
    assert!(!is_error(&r), "{}", text(&r));
    let state = Json::parse(&text(&r)).unwrap_or(Json::Null);
    let field = |name: &str| state.get(name).and_then(Json::as_str).map(str::to_owned);
    assert_eq!(state.get("focused").and_then(Json::as_bool), Some(true));
    assert_eq!(state.get("id").and_then(Json::as_u64), Some(7));
    assert_eq!(field("keyboard").as_deref(), Some("email"));
    assert_eq!(field("autofill").as_deref(), Some("email"));
    assert_eq!(field("enter").as_deref(), Some("next"));
    assert_eq!(field("capitalization").as_deref(), Some("words"));
    assert_eq!(state.get("secret").and_then(Json::as_bool), Some(false));
    assert_eq!(state.get("multiline").and_then(Json::as_bool), Some(false));
    assert_eq!(
        state
            .get("caret")
            .and_then(|caret| caret.get("height"))
            .and_then(Json::as_f64),
        Some(18.0)
    );

    c.host.text_input = Some(Some(ImeState {
        widget: WidgetId(8),
        caret: LayoutRect::new(0.0, 0.0, 1.0, 18.0),
        traits: TextInputTraits::password().with_autocorrect(true),
        tab_next: false,
        tab_prev: false,
    }));
    let r = c.call("read_text_input", Json::Null);
    let state = Json::parse(&text(&r)).unwrap_or(Json::Null);
    assert_eq!(state.get("secret").and_then(Json::as_bool), Some(true));
    assert_eq!(
        state.get("autocorrect").and_then(Json::as_bool),
        Some(false),
        "a secret is never corrected"
    );
    assert!(matches!(state.get("autofill"), Some(Json::Null)));
    Ok(())
}

#[test]
fn feedback_requests_are_listed_with_their_outcome() -> Result<(), McpError> {
    use iron_engine_core::core::feedback::{
        FeedbackKind, FeedbackOutcome, FeedbackRecord, FeedbackSettings,
    };
    let mut c = Client::new(dev()?);
    let r = c.call("read_feedback", Json::Null);
    assert!(is_error(&r), "a host without the service says so");

    c.host.feedback = Some(iron_mcp::server::FeedbackReport {
        settings: FeedbackSettings::new(),
        total: 2,
        records: vec![
            FeedbackRecord {
                seq: 1,
                kind: FeedbackKind::Tap,
                haptic: FeedbackOutcome::Performed,
                sound: FeedbackOutcome::Disabled,
            },
            FeedbackRecord {
                seq: 2,
                kind: FeedbackKind::LongPress,
                haptic: FeedbackOutcome::Unsupported,
                sound: FeedbackOutcome::Disabled,
            },
        ],
    });
    let r = c.call("read_feedback", Json::Null);
    assert!(!is_error(&r), "{}", text(&r));
    let report = Json::parse(&text(&r)).unwrap_or(Json::Null);
    assert_eq!(report.get("total").and_then(Json::as_u64), Some(2));
    let settings = report.get("settings");
    assert_eq!(
        settings
            .and_then(|s| s.get("haptics"))
            .and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        settings
            .and_then(|s| s.get("sounds"))
            .and_then(Json::as_bool),
        Some(false)
    );
    let records = report
        .get("records")
        .and_then(Json::as_array)
        .map(<[Json]>::to_vec)
        .unwrap_or_default();
    let row = |at: usize, name: &str| {
        records
            .get(at)
            .and_then(|record| record.get(name))
            .and_then(Json::as_str)
            .map(str::to_owned)
    };
    assert_eq!(records.len(), 2);
    assert_eq!(row(0, "kind").as_deref(), Some("tap"));
    assert_eq!(row(0, "haptic").as_deref(), Some("performed"));
    assert_eq!(row(0, "sound").as_deref(), Some("disabled"));
    assert_eq!(row(1, "kind").as_deref(), Some("long_press"));
    assert_eq!(row(1, "haptic").as_deref(), Some("unsupported"));

    let r = c.call(
        "read_feedback",
        Json::object([("since", Json::Number(1.0))]),
    );
    let report = Json::parse(&text(&r)).unwrap_or(Json::Null);
    assert_eq!(
        report
            .get("records")
            .and_then(Json::as_array)
            .map(<[Json]>::len),
        Some(1)
    );
    let r = c.call("read_feedback", Json::object([("since", Json::str("x"))]));
    assert!(is_error(&r), "{}", text(&r));
    Ok(())
}

#[test]
fn notices_on_screen_are_listed() -> Result<(), McpError> {
    use iron_engine_core::core::accessibility::AccessibleLive;
    let mut c = Client::new(dev()?);
    let mut snack = node(40, AccessibilityRole::Status, "Project saved", 0.0);
    snack.live = Some(AccessibleLive::Polite);
    c.tree.insert_node(snack, Some(WidgetId(1)));
    c.tree.insert_node(
        node(41, AccessibilityRole::Alert, "No disk space", 0.0),
        Some(WidgetId(1)),
    );
    let r = c.call("read_notices", Json::Null);
    assert!(!is_error(&r), "{}", text(&r));
    let t = text(&r);
    assert!(t.contains("Project saved") && t.contains("polite"), "{t}");
    assert!(t.contains("No disk space") && t.contains("Alert"), "{t}");
    assert!(!t.contains("Save"), "buttons are not notices: {t}");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn exact_labels_roles_on_any_tool_and_waits_in_ms() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.tree.insert_node(
        node(50, AccessibilityRole::StaticText, "Exporting 9%", 0.0),
        Some(WidgetId(1)),
    );
    c.tree.insert_node(
        node(51, AccessibilityRole::Button, "9", 20.0).with_focusable(true),
        Some(WidgetId(1)),
    );
    c.tree.insert_node(
        node(52, AccessibilityRole::StaticText, "9", 40.0),
        Some(WidgetId(1)),
    );
    // "9" alone is ambiguous; with the role it is the button.
    let r = c.call(
        "click",
        args(&[("label", Json::str("9")), ("role", Json::str("button"))]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(c.take_log(), ["action Click(WidgetId(51))"]);
    // label_exact: "Exporting" does not match "Exporting 9%".
    let r = c.call(
        "assert",
        args(&[
            ("label", Json::str("Exporting")),
            ("label_exact", Json::Bool(true)),
        ]),
    );
    assert!(is_error(&r), "{}", text(&r));
    let r = c.call(
        "assert",
        args(&[
            ("label", Json::str("Exporting 9%")),
            ("label_exact", Json::Bool(true)),
        ]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    // wait_for in ms: 100 ms is at least 6 frames at 60 Hz and at least
    // 100 ms of real time, however fast the frames come.
    let start = std::time::Instant::now();
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("wait_for")),
            (
                "arguments",
                args(&[("label", Json::str("never")), ("timeout_ms", n(100.0))]),
            ),
        ]),
    );
    let mut frames = 0;
    while c.replies.borrow().is_empty() && frames < 1_000_000 {
        c.frame();
        frames += 1;
    }
    assert!(frames >= 6, "{frames}");
    assert!(
        start.elapsed() >= std::time::Duration::from_millis(100),
        "{:?}",
        start.elapsed()
    );
    Ok(())
}

/// `scroll` over a short sheet scrolled the
/// first page and reached the end on the second; that page made the call
/// "nothing scrolled". The pages that moved count.
#[test]
fn scroll_reports_the_pages_that_moved_up_to_the_end() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.host.wheel_room = 1;
    let r = c.call(
        "scroll",
        args(&[
            ("label", Json::str("Save")),
            ("direction", Json::str("down")),
            ("pages", n(3.0)),
        ]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert!(text(&r).contains("1 of 3"), "{}", text(&r));
    c.host.wheel_room = 3;
    let r = c.call(
        "scroll",
        args(&[("label", Json::str("Save")), ("pages", n(3.0))]),
    );
    assert!(text(&r).contains("scrolled 3 page(s) down"), "{}", text(&r));
    Ok(())
}

/// a button below the fold of a sheet
/// refused `click` ("refused (disabled, hidden or not applicable)"). The node
/// is scrolled into view first and the click retried; when nothing can
/// scroll it, the error says it is not visible.
#[test]
fn click_scrolls_a_clipped_node_into_view_first() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.host.clipped = Some(2);
    let r = c.call_within("click", args(&[("label", Json::str("Save"))]), 5);
    assert!(!is_error(&r), "{}", text(&r));
    assert!(c.take_log().iter().any(|l| l == "reveal 2"));
    c.host.clipped = Some(2);
    c.host.stuck = true;
    let r = c.call_within("click", args(&[("label", Json::str("Save"))]), 5);
    assert!(is_error(&r));
    assert!(text(&r).contains("not visible"), "{}", text(&r));
    Ok(())
}

/// `press_keys` on a slider below the fold
/// of a sheet answered "pressed End" while the key went to the app's own
/// shortcut. The target is scrolled into view and focused first; when
/// nothing can, no key is sent and the error says why.
#[test]
fn keys_on_a_clipped_node_scroll_it_into_view_first() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.host.clipped = Some(7);
    let r = c.call_within(
        "press_keys",
        args(&[("label", Json::str("Password")), ("keys", Json::str("End"))]),
        5,
    );
    assert!(!is_error(&r), "{}", text(&r));
    let log = c.take_log();
    let reveal = log.iter().position(|l| l == "reveal 7");
    let key = log.iter().position(|l| l.starts_with("key 35"));
    assert!(
        matches!((reveal, key), (Some(r), Some(k)) if r < k),
        "revealed, then End sent: {log:?}"
    );
    c.host.clipped = Some(7);
    c.host.stuck = true;
    let r = c.call_within(
        "press_keys",
        args(&[("label", Json::str("Password")), ("keys", Json::str("End"))]),
        5,
    );
    assert!(is_error(&r));
    assert!(text(&r).contains("nothing was sent"), "{}", text(&r));
    assert!(
        !c.take_log().iter().any(|l| l.starts_with("key 35")),
        "no key went elsewhere"
    );
    let r = c.call_within("focus", args(&[("label", Json::str("Password"))]), 5);
    assert!(is_error(&r), "focus says it could not");
    Ok(())
}

/// a clip's warning lives in its node's
/// description ("Little slack in the transition"); the tree shows it and
/// `assert`/`wait_for` can check it, as a screen reader reads it.
#[test]
fn the_description_is_in_the_tree_and_can_be_checked() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.frame();
    c.send(
        "resources/read",
        Json::object([("uri", Json::str("iron://ui/accessibility-tree"))]),
    );
    c.frame();
    let tree = c.replies.borrow_mut().pop().unwrap_or_default();
    assert!(tree.contains("Little slack in the transition"), "{tree}");
    assert!(tree.contains("description"), "{tree}");
    let r = c.call(
        "assert",
        args(&[
            ("label", Json::str("More")),
            ("description", Json::str("Little slack")),
        ]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    let r = c.call(
        "assert",
        args(&[
            ("label", Json::str("More")),
            ("description", Json::str("No slack")),
        ]),
    );
    assert!(is_error(&r));
    assert!(text(&r).contains("description"), "{}", text(&r));
    Ok(())
}

#[test]
fn press_keys_takes_the_official_names_and_the_old_ones() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    for keys in [
        "Left",
        "ArrowLeft",
        "arrowleft",
        "Ctrl+Comma",
        "Ctrl+,",
        "Escape",
        "Esc",
    ] {
        let r = c.call("press_keys", args(&[("keys", Json::str(keys))]));
        assert!(!is_error(&r), "{keys}: {}", text(&r));
    }
    assert_eq!(
        c.take_log(),
        [
            "key 37 ctrl=false",
            "key 37 ctrl=false",
            "key 37 ctrl=false",
            "key 188 ctrl=true",
            "key 188 ctrl=true",
            "key 27 ctrl=false",
            "key 27 ctrl=false",
        ]
    );
    // What the recorder never writes is still not a key a script presses.
    for keys in ["CapsLock", "Numpad5", "BrowserBack", "Process", "F13"] {
        let r = c.call("press_keys", args(&[("keys", Json::str(keys))]));
        assert!(is_error(&r), "{keys} must stay unknown");
    }
    Ok(())
}

/// A `run_script` cancelled while one of its realistic clicks holds
/// the button down lets go of it, as a cancelled `pointer` call does.
#[test]
fn a_script_cancelled_mid_click_releases_the_button() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    let steps = Json::Array(vec![Json::object([
        ("tool", Json::str("pointer")),
        ("arguments", args(&[("label", Json::str("Save"))])),
    ])]);
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("run_script")),
            ("arguments", args(&[("steps", steps)])),
        ]),
    );
    let script_id = c.next - 1;
    for _ in 0..3 {
        c.frame();
        if c.host.log.iter().any(|l| l.contains("Press")) {
            break;
        }
    }
    let log = c.take_log();
    assert!(
        log.iter().any(|l| l.contains("Press")) && !log.iter().any(|l| l.contains("Release")),
        "the click is held: {log:?}"
    );
    let cancel = Json::object([
        ("jsonrpc", Json::str("2.0")),
        ("method", Json::str("notifications/cancelled")),
        (
            "params",
            Json::object([("requestId", Json::Number(script_id as f64))]),
        ),
    ])
    .to_text();
    c.server.handle_text(&mut c.host, &cancel, Box::new(|_| {}));
    assert!(
        c.take_log().iter().any(|l| l.contains("Release Primary")),
        "the cancelled script let go of the button"
    );
    Ok(())
}
