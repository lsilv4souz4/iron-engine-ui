//! MCP tools: an honest confirmation, a script that does what a direct call
//! does, bounded waits and captures, privacy and clean-up, and the measures
//! the tools lacked.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::security::SecurityProfile;
use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibilityTree, AccessibleNode, SemanticAction,
};
use iron_engine_core::core::widget::WidgetId;
use iron_engine_core::layout::engine::LayoutRect;
use iron_mcp::json::Json;
use iron_mcp::server::McpCaptureError;
use iron_mcp::{
    AppHooks, FileInput, McpConfig, McpError, McpHost, McpServer, PointerButton, PointerInput,
};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct FakeHost {
    /// Everything injected, in order, as text.
    log: Vec<String>,
    /// Nodes that refuse the focus and the click (disabled, or clipped).
    refuse: Vec<u64>,
    /// Nodes `reveal` scrolls into view: the test moves them on the next frame.
    revealed: Vec<u64>,
    /// The window capture (`capture_rgba`) and the GPU copy (`take_frame_capture`).
    window_px: (u32, u32),
    gpu_px: Option<(u32, u32)>,
    gpu_asked: bool,
    gpu_ready: bool,
    recording: bool,
    stress: Option<bool>,
    animating: bool,
}

impl McpHost for FakeHost {
    fn dispatch_action(&mut self, action: &SemanticAction) -> bool {
        self.log.push(format!("action {action:?}"));
        match action {
            SemanticAction::Click(id) | SemanticAction::Focus(id) => !self.refuse.contains(&id.0),
            _ => true,
        }
    }
    fn inject_key(&mut self, code: u32, ctrl: bool) -> bool {
        self.log.push(format!("key {code} ctrl={ctrl}"));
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
        let (w, h) = if self.window_px == (0, 0) {
            (4, 2)
        } else {
            self.window_px
        };
        Ok((w, h, vec![10; (w * h * 4) as usize]))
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
    fn inject_file(&mut self, input: FileInput, x: f32, y: f32) -> bool {
        self.log.push(format!("file {input:?} {x},{y}"));
        true
    }
    fn stash_file(&mut self, name: &str, bytes: Vec<u8>) -> Result<String, String> {
        self.log.push(format!("stash {name} {}", bytes.len()));
        let path = iron_engine_core::core::file_drop::web_drop_path(77, name);
        iron_engine_core::core::file_drop::stash_web_file(&path, bytes.into());
        Ok(path)
    }
    fn reveal(&mut self, id: WidgetId) -> bool {
        self.log.push(format!("reveal {}", id.0));
        self.revealed.push(id.0);
        true
    }
    fn is_animating(&self) -> Option<bool> {
        Some(self.animating)
    }
    fn set_input_recording(&mut self, on: bool) -> bool {
        self.recording = on;
        true
    }
    fn set_stress_rebuild(&mut self, on: bool) -> Result<String, String> {
        self.stress = Some(on);
        Ok(format!("stress_rebuild={on}"))
    }
    fn request_frame_capture(&mut self) -> bool {
        match self.gpu_px {
            Some(_) => {
                self.gpu_asked = true;
                true
            }
            None => false,
        }
    }
    fn take_frame_capture(
        &mut self,
    ) -> Option<Result<iron_mcp::server::FrameImage, McpCaptureError>> {
        let (w, h) = self.gpu_px?;
        if !self.gpu_asked {
            return None;
        }
        if !self.gpu_ready {
            self.gpu_ready = true;
            return None;
        }
        self.gpu_asked = false;
        self.gpu_ready = false;
        Some(Ok((w, h, vec![200; (w * h * 4) as usize])))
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
    t.insert_node(
        node(3, AccessibilityRole::TextField, "Password", 20.0)
            .with_value("x")
            .with_password(true)
            .with_focusable(true),
        Some(WidgetId(1)),
    );
    t.insert_node(
        node(4, AccessibilityRole::TextField, "Name", 40.0)
            .with_value("Ana")
            .with_focusable(true),
        Some(WidgetId(1)),
    );
    let mut off = node(5, AccessibilityRole::TextField, "Locked", 60.0).with_focusable(true);
    off.is_disabled = true;
    t.insert_node(off, Some(WidgetId(1)));
    // Far below the window: scrolled out of view.
    t.insert_node(
        AccessibleNode::new(
            WidgetId(6),
            AccessibilityRole::Button,
            LayoutRect::new(0.0, 5000.0, 10.0, 10.0),
        )
        .with_label("Footer")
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
        self.call_within(tool, args, 4)
    }
    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.host.log)
    }
}

fn texts(reply: &Json) -> Vec<String> {
    reply
        .get("result")
        .and_then(|r| r.get("content"))
        .and_then(Json::as_array)
        .map(|c| {
            c.iter()
                .filter_map(|c| c.get("text").and_then(Json::as_str).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn text(reply: &Json) -> String {
    texts(reply).pop().unwrap_or_default()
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

fn step(tool: &str, arguments: Json) -> Json {
    Json::object([("tool", Json::str(tool)), ("arguments", arguments)])
}

fn dev() -> Result<McpConfig, McpError> {
    let profile = SecurityProfile {
        mcp_allowed: true,
        ..SecurityProfile::default()
    };
    Ok(McpConfig::development(&profile)?.with_rate_limit(None))
}

/// A script of 200 steps was approved after showing 120 characters.
#[test]
fn the_confirmation_of_a_script_lists_every_step() -> Result<(), McpError> {
    let mut c = Client::new(dev()?.with_confirmation(true));
    let steps: Vec<Json> = (0..200)
        .map(|i| step("click", args(&[("id", n(2.0 + f64::from(i % 3)))])))
        .collect();
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("run_script")),
            ("arguments", args(&[("steps", Json::Array(steps))])),
        ]),
    );
    let waiting = c.server.stats().confirmations;
    assert_eq!(waiting.len(), 1, "the call waits for the user");
    let shown = &waiting[0].1;
    assert!(shown.contains("200 step"), "{shown}");
    assert!(
        shown.contains("\n200. click {\"id\":"),
        "the last step is listed: ...{}",
        &shown[shown.len().saturating_sub(80)..]
    );
    assert!(!shown.contains('…'), "nothing is cut");
    assert_eq!(shown.lines().count(), 201, "a header and one line per step");
    Ok(())
}

/// A password typed by a script is never shown, not even to the user who
/// approves it.
#[test]
fn the_confirmation_masks_text_for_a_password_field() -> Result<(), McpError> {
    let mut c = Client::new(dev()?.with_confirmation(true));
    // A frame teaches the server which nodes are passwords.
    c.call("wait_for_frame", Json::Null);
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("run_script")),
            (
                "arguments",
                args(&[(
                    "steps",
                    Json::Array(vec![
                        step(
                            "type",
                            args(&[
                                ("label", Json::str("Password")),
                                ("text", Json::str("hunter2")),
                            ]),
                        ),
                        step(
                            "type",
                            args(&[("label", Json::str("Name")), ("text", Json::str("Ana"))]),
                        ),
                    ]),
                )]),
            ),
        ]),
    );
    let waiting = c.server.stats().confirmations;
    let shown = &waiting[0].1;
    assert!(!shown.contains("hunter2"), "{shown}");
    assert!(shown.contains("Ana"), "{shown}");
    assert!(shown.contains("type"), "{shown}");
    Ok(())
}

fn annotation(tools: &[Json], name: &str, key: &str) -> Option<bool> {
    tools
        .iter()
        .find(|t| t.get("name").and_then(Json::as_str) == Some(name))
        .and_then(|t| t.get("annotations"))
        .and_then(|a| a.get(key))
        .and_then(Json::as_bool)
}

/// `destructiveHint` was false for every tool, run_script included.
#[test]
fn each_tool_says_what_it_can_destroy() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.send("tools/list", Json::Null);
    let reply = c.replies.borrow_mut().pop().unwrap_or_default();
    let reply = Json::parse(&reply).unwrap_or(Json::Null);
    let tools = reply
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(Json::as_array)
        .map(<[Json]>::to_vec)
        .unwrap_or_default();
    assert_eq!(tools.len(), iron_mcp::all_tools().count());
    for destroys in [
        "run_script",
        "drop_files",
        "paste",
        "click",
        "type",
        "dialog_answer",
    ] {
        assert_eq!(
            annotation(&tools, destroys, "destructiveHint"),
            Some(true),
            "{destroys}"
        );
        assert_eq!(annotation(&tools, destroys, "readOnlyHint"), Some(false));
    }
    for reads in [
        "read_value",
        "inspect_tree",
        "wait_for",
        "assert",
        "capture_compare",
    ] {
        assert_eq!(
            annotation(&tools, reads, "readOnlyHint"),
            Some(true),
            "{reads}"
        );
    }
    // A screenshot with a `baseline` writes a file: not read-only.
    assert_eq!(
        annotation(&tools, "capture_screenshot", "readOnlyHint"),
        Some(false)
    );
    assert_eq!(
        annotation(&tools, "capture_screenshot", "destructiveHint"),
        Some(false)
    );
    Ok(())
}

/// The one table of hints covers each tool once, and agrees with the flag
/// that builds the default allowlist (the one exception is the screenshot).
#[test]
fn the_hint_table_matches_the_tool_tables() {
    let mut seen = std::collections::BTreeSet::new();
    for (name, mutating, _) in iron_mcp::all_tools() {
        let hints = iron_mcp::tool_hints(name);
        assert!(hints.is_some(), "{name} has no row in TOOL_HINTS");
        let hints = hints.unwrap_or(iron_mcp::ToolHints {
            read_only: false,
            destructive: false,
            idempotent: false,
        });
        if *name != "capture_screenshot" {
            assert_eq!(hints.read_only, !mutating, "{name}");
        }
        assert!(
            !hints.destructive || !hints.read_only,
            "{name}: a read-only tool cannot destroy"
        );
        assert!(seen.insert(*name), "{name} listed twice");
    }
    assert_eq!(seen.len(), iron_mcp::TOOL_HINTS.len(), "a row for no tool");
}

/// A13: a screenshot with a baseline is a write, so it is confirmed; one
/// without is not.
#[test]
fn a_screenshot_with_a_baseline_waits_for_the_user() -> Result<(), McpError> {
    let mut c = Client::new(dev()?.with_confirmation(true));
    let plain = c.call("capture_screenshot", Json::Null);
    assert!(!is_error(&plain), "{}", text(&plain));
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("capture_screenshot")),
            ("arguments", args(&[("baseline", Json::str("home"))])),
        ]),
    );
    assert_eq!(c.server.stats().confirmations.len(), 1);
    Ok(())
}

/// A13, M17: names Windows keeps for devices and streams are refused, by
/// the one function both tools use.
#[test]
fn reserved_and_unsafe_file_names_are_refused_in_one_place() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.server.set_baseline_dir(None);
    for bad in ["CON", "nul", "COM1", "aux.png", "LPT9", "com3.x", "Prn"] {
        let reply = c.call("capture_screenshot", args(&[("baseline", Json::str(bad))]));
        assert!(is_error(&reply), "baseline {bad}: {}", text(&reply));
        assert!(text(&reply).contains("reserved"), "{}", text(&reply));
    }
    for bad in [
        "CON", "NUL", "COM1", "con.txt", "a.txt:s", "a.", "a ", "bad|name", "q?.txt", "x*y",
        ".hidden", "a\u{7}b",
    ] {
        let reply = c.call(
            "drop_files",
            args(&[
                ("x", n(10.0)),
                ("y", n(10.0)),
                (
                    "files",
                    Json::Array(vec![args(&[
                        ("name", Json::str(bad)),
                        ("base64", Json::str("AAAA")),
                    ])]),
                ),
            ]),
        );
        assert!(is_error(&reply), "drop {bad:?}: {}", text(&reply));
    }
    assert!(
        !c.take_log().iter().any(|l| l.starts_with("stash")),
        "nothing was stashed"
    );
    // A plain name still works.
    let ok = c.call(
        "drop_files",
        args(&[
            ("x", n(10.0)),
            ("y", n(10.0)),
            (
                "files",
                Json::Array(vec![args(&[
                    ("name", Json::str("notes.txt")),
                    ("base64", Json::str("AAAA")),
                ])]),
            ),
        ]),
    );
    assert!(!is_error(&ok), "{}", text(&ok));
    let ok = c.call(
        "capture_screenshot",
        args(&[("baseline", Json::str("home-1.v2"))]),
    );
    assert!(!is_error(&ok), "{}", text(&ok));
    Ok(())
}

fn run_script(c: &mut Client, steps: Vec<Json>, frames: usize) -> Json {
    c.call_within("run_script", args(&[("steps", Json::Array(steps))]), frames)
}

fn typed(log: &[String]) -> Vec<&String> {
    log.iter().filter(|l| l.starts_with("text ")).collect()
}

/// A4: `type` into a disabled field, inside a script, sent the text to
/// whatever had the focus. The direct call refuses; so does the script.
#[test]
fn a_script_cannot_type_into_a_disabled_field() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.host.refuse = vec![5];
    let direct = c.call(
        "type",
        args(&[("id", n(5.0)), ("text", Json::str("secret"))]),
    );
    assert!(is_error(&direct), "{}", text(&direct));
    assert!(typed(&c.host.log).is_empty(), "direct: {:?}", c.host.log);
    c.take_log();
    let scripted = run_script(
        &mut c,
        vec![step(
            "type",
            args(&[("id", n(5.0)), ("text", Json::str("secret"))]),
        )],
        4,
    );
    assert!(is_error(&scripted), "{}", text(&scripted));
    assert!(text(&scripted).contains("disabled"), "{}", text(&scripted));
    assert!(
        typed(&c.host.log).is_empty(),
        "the text went to the focused field: {:?}",
        c.host.log
    );
    Ok(())
}

/// A4: keys too, and the other tools that focus a node first.
#[test]
fn a_script_sends_no_key_to_a_node_that_refused_the_focus() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.host.refuse = vec![5];
    for (tool, extra) in [
        ("press_keys", ("keys", Json::str("Enter"))),
        ("type_keys", ("text", Json::str("ab"))),
        ("paste", ("text", Json::str("zz"))),
        ("ime", ("commit", Json::str("zz"))),
    ] {
        c.take_log();
        let reply = run_script(&mut c, vec![step(tool, args(&[("id", n(5.0)), extra]))], 4);
        assert!(is_error(&reply), "{tool}: {}", text(&reply));
        let sent: Vec<_> = c
            .host
            .log
            .iter()
            .filter(|l| l.starts_with("key ") || l.starts_with("text ") || l.starts_with("preedit"))
            .collect();
        assert!(sent.is_empty(), "{tool}: {:?}", c.host.log);
    }
    Ok(())
}

/// A3: `pointer` on a node scrolled out of view: the direct call scrolls it
/// in first; the script used to fail with "outside the window".
#[test]
fn a_script_scrolls_a_node_into_view_like_a_direct_call() -> Result<(), McpError> {
    for scripted in [false, true] {
        let mut c = Client::new(dev()?);
        let target = args(&[("label", Json::str("Footer"))]);
        if scripted {
            c.send(
                "tools/call",
                Json::object([
                    ("name", Json::str("run_script")),
                    (
                        "arguments",
                        args(&[("steps", Json::Array(vec![step("pointer", target)]))]),
                    ),
                ]),
            );
        } else {
            c.send(
                "tools/call",
                Json::object([("name", Json::str("pointer")), ("arguments", target)]),
            );
        }
        for _ in 0..12 {
            if !c.replies.borrow().is_empty() {
                break;
            }
            c.frame();
            // The host scrolled the node: it is inside the window now.
            if c.host.revealed.contains(&6) {
                if let Some(node) = c.tree.nodes.get_mut(&WidgetId(6)) {
                    node.bounds = LayoutRect::new(0.0, 100.0, 10.0, 10.0);
                }
            }
        }
        let text_reply = c.replies.borrow_mut().pop().unwrap_or_default();
        let reply = Json::parse(&text_reply).unwrap_or(Json::Null);
        assert!(!is_error(&reply), "scripted={scripted}: {}", text(&reply));
        assert!(
            c.host.log.iter().any(|l| l == "reveal 6"),
            "scripted={scripted}: {:?}",
            c.host.log
        );
        assert!(
            c.host.log.iter().any(|l| l.starts_with("pointer Press")),
            "scripted={scripted}: the click ran: {:?}",
            c.host.log
        );
        if scripted {
            // The run_script call and its one step, each counted once, however
            // many frames the step waited.
            assert_eq!(c.server.stats().calls, 2);
        }
    }
    Ok(())
}

/// A6: a capture of 6 Mpx (a 3000 x 2000 window) answered with a 24 MB PNG
/// and a 32 MB reply, with no way to ask for less. Now it is refused, and the
/// message says which scale fits; `scale` brings it under the limit.
#[test]
fn a_capture_above_the_pixel_limit_is_refused_and_scale_fits_it() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.server.set_baseline_dir(None);
    c.host.window_px = (3000, 2000);
    let big = c.call("capture_screenshot", Json::Null);
    assert!(is_error(&big), "{}", text(&big));
    let why = text(&big);
    assert!(why.contains("3000x2000"), "{why}");
    assert!(why.contains("scale"), "{why}");
    assert!(why.contains("0.83"), "the scale that fits is named: {why}");
    let ok = c.call("capture_screenshot", args(&[("scale", n(0.1))]));
    assert!(!is_error(&ok), "{}", text(&ok));
    assert_eq!(png_size(&image_data(&ok)), Some((300, 200)));
    assert!(text(&ok).contains("300x200 px"), "{}", text(&ok));
    // What a bad scale says.
    for bad in [n(0.0), n(1.5), n(-1.0), Json::str("big")] {
        let reply = c.call("capture_screenshot", args(&[("scale", bad)]));
        assert!(is_error(&reply), "{}", text(&reply));
        assert!(text(&reply).contains("scale"), "{}", text(&reply));
    }
    // The comparison takes the same scale: baseline and now are the same size.
    let kept = c.call(
        "capture_screenshot",
        args(&[("scale", n(0.1)), ("baseline", Json::str("half"))]),
    );
    assert!(!is_error(&kept), "{}", text(&kept));
    let same = c.call(
        "capture_compare",
        args(&[("baseline", Json::str("half")), ("scale", n(0.1))]),
    );
    assert!(!is_error(&same), "{}", text(&same));
    let unscaled = c.call("capture_compare", args(&[("baseline", Json::str("half"))]));
    assert!(is_error(&unscaled), "{}", text(&unscaled));
    // The resource has no scale to give: it refuses, and points to the tool.
    c.send(
        "resources/read",
        Json::object([("uri", Json::str("iron://ui/capture.png"))]),
    );
    for _ in 0..4 {
        c.frame();
    }
    let reply = c.replies.borrow_mut().pop().unwrap_or_default();
    assert!(reply.contains("\"error\""), "{reply}");
    assert!(reply.contains("capture_screenshot"), "{reply}");
    Ok(())
}

/// A7: a node scrolled out of the window gave a capture of width 0 and the
/// answer "BadData".
#[test]
fn a_capture_of_a_node_outside_the_window_says_so() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    let reply = c.call(
        "capture_screenshot",
        args(&[("label", Json::str("Footer"))]),
    );
    assert!(is_error(&reply), "{}", text(&reply));
    let why = text(&reply);
    assert!(why.contains("outside the window"), "{why}");
    assert!(why.contains("scroll"), "{why}");
    assert!(!why.contains("BadData"), "{why}");
    Ok(())
}

/// A8: `pointer` refuses a point outside the window; `hover` answered ok and
/// moved nothing anybody could see.
#[test]
fn hover_outside_the_window_is_refused_like_the_pointer() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    for tool in ["pointer", "hover"] {
        let off = c.call(tool, args(&[("x", n(9999.0)), ("y", n(9999.0))]));
        assert!(is_error(&off), "{tool}: {}", text(&off));
        assert!(text(&off).contains("outside the window"), "{}", text(&off));
        let far = c.call(tool, args(&[("label", Json::str("Footer"))]));
        assert!(is_error(&far), "{tool}: {}", text(&far));
        // A pointer click holds the button for a few frames.
        let inside = c.call_within(tool, args(&[("x", n(100.0)), ("y", n(100.0))]), 12);
        assert!(!is_error(&inside), "{tool}: {}", text(&inside));
    }
    Ok(())
}

/// The clock is one for the whole process: tests that freeze it take turns.
static CLOCK_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn recorded_steps(c: &mut Client) -> (String, String) {
    let stopped = c.call("record", args(&[("action", Json::str("stop"))]));
    assert!(!is_error(&stopped), "{}", text(&stopped));
    let body = text(&stopped);
    let notes = Json::parse(&body)
        .ok()
        .and_then(|j| j.get("notes").map(Json::to_text))
        .unwrap_or_default();
    (body, notes)
}

/// A9: the user's own typing into a password is left out of a recording, and
/// the agent's was written in full.
#[test]
fn a_recording_never_keeps_what_the_agent_types_into_a_password() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    // A frame teaches the server which nodes are passwords.
    c.call("wait_for_frame", Json::Null);
    let started = c.call("record", args(&[("action", Json::str("start"))]));
    assert!(!is_error(&started), "{}", text(&started));
    c.call(
        "type",
        args(&[
            ("label", Json::str("Password")),
            ("text", Json::str("s3cret-a")),
        ]),
    );
    c.call(
        "type_keys",
        args(&[("id", n(3.0)), ("text", Json::str("s3cret-b"))]),
    );
    c.call(
        "ime",
        args(&[("id", n(3.0)), ("commit", Json::str("s3cret-c"))]),
    );
    // No target: the text goes to the focused node, a password field.
    if let Some(field) = c.tree.nodes.get_mut(&WidgetId(3)) {
        field.is_focused = true;
    }
    c.call("wait_for_frame", Json::Null);
    c.call("type", args(&[("text", Json::str("s3cret-d"))]));
    if let Some(field) = c.tree.nodes.get_mut(&WidgetId(3)) {
        field.is_focused = false;
    }
    c.call("wait_for_frame", Json::Null);
    c.call(
        "type",
        args(&[
            ("label", Json::str("Name")),
            ("text", Json::str("Ana Lima")),
        ]),
    );
    let (steps, notes) = recorded_steps(&mut c);
    assert!(!steps.contains("s3cret"), "{steps}");
    assert!(
        steps.contains("Ana Lima"),
        "an ordinary field is recorded: {steps}"
    );
    assert_eq!(steps.matches("\"tool\":\"type").count(), 4, "{steps}");
    assert!(notes.contains("password"), "{notes}");
    Ok(())
}

/// A10 (web): the bytes of a file that was only dragged over and taken away
/// were kept for the life of the page.
#[test]
fn a_cancelled_drag_lets_go_of_the_bytes_it_stashed() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    let reply = c.call(
        "drop_files",
        args(&[
            ("x", n(10.0)),
            ("y", n(10.0)),
            ("cancel", Json::Bool(true)),
            (
                "files",
                Json::Array(vec![args(&[
                    ("name", Json::str("clip.bin")),
                    ("base64", Json::str("AAAA")),
                ])]),
            ),
        ]),
    );
    assert!(!is_error(&reply), "{}", text(&reply));
    assert!(
        iron_engine_core::core::file_drop::take_web_file("web-drop://77/clip.bin").is_none(),
        "the stashed bytes are still held"
    );
    Ok(())
}

/// A11: nothing undid what the agent left on when it went away.
#[test]
fn the_end_of_a_session_undoes_the_clock_the_recording_and_the_stress() -> Result<(), McpError> {
    let _alone = CLOCK_TESTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    struct Resume;
    impl Drop for Resume {
        fn drop(&mut self) {
            iron_engine_runtime::conductor::resume_time();
        }
    }
    let _resume = Resume;
    let mut c = Client::new(dev()?);
    assert!(!is_error(
        &c.call("clock", args(&[("action", Json::str("freeze"))]))
    ));
    assert!(!is_error(
        &c.call("record", args(&[("action", Json::str("start"))]))
    ));
    assert!(!is_error(&c.call(
        "set_system",
        args(&[("stress_rebuild", Json::Bool(true))])
    )));
    assert!(iron_engine_runtime::conductor::time_frozen());
    assert!(c.host.recording);
    assert_eq!(c.host.stress, Some(true));
    assert!(c.server.wants_semantics(), "a recording asks for the tree");
    // A call that waits for the user when the client goes away.
    c.server.end_session(&mut c.host);
    assert!(
        !iron_engine_runtime::conductor::time_frozen(),
        "the clock runs again"
    );
    assert!(!c.host.recording, "the host stops handing over input");
    assert_eq!(
        c.host.stress,
        Some(false),
        "the screen is not rebuilt every frame"
    );
    assert!(!c.server.wants_semantics(), "no tree is built for nobody");
    assert_eq!(
        text(&c.call("record", args(&[("action", Json::str("status"))]))),
        "not recording"
    );
    // A second end changes nothing and says nothing.
    c.server.end_session(&mut c.host);
    Ok(())
}

/// What `end_session` leaves alone: a clock the agent did not freeze.
#[test]
fn the_end_of_a_session_leaves_a_clock_the_app_froze_itself() -> Result<(), McpError> {
    let _alone = CLOCK_TESTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    iron_engine_runtime::conductor::freeze_time();
    let mut c = Client::new(dev()?);
    c.server.end_session(&mut c.host);
    let still = iron_engine_runtime::conductor::time_frozen();
    iron_engine_runtime::conductor::resume_time();
    assert!(
        still,
        "the session did not freeze it, so it does not thaw it"
    );
    Ok(())
}

/// The observer is one for the whole process: tests that feed it take turns.
static OBSERVER_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn draw_frames(count: u32, length_ms: f64) {
    let observer = iron_engine_runtime::observe::global();
    for i in 0..count {
        let start = f64::from(i) * 16.0;
        observer.frame(iron_engine_runtime::observe::FrameRecord {
            start_ms: start,
            end_ms: start + length_ms,
            cpu_layout_ms: 1.0,
            cpu_paint_ms: 1.0,
            cpu_tick_ms: 1.0,
            submit_ms: None,
            present_ms: None,
            cause: "animation",
        });
    }
}

/// The measures `assert_perf` lacked: CPU of the process, threads, GPU busy
/// share, and how many frames the p95 was made of.
#[test]
fn assert_perf_limits_cpu_threads_gpu_and_says_how_many_frames_made_the_p95() -> Result<(), McpError>
{
    let _alone = OBSERVER_TESTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let observer = iron_engine_runtime::observe::global();
    let mut c = Client::new(dev()?);
    observer.set_enabled(true);
    observer.reset();
    draw_frames(40, 8.0);
    // Half a core over a second; twelve threads; the GPU busy 10 % of the time.
    observer.sample_process(1000.0, Some(0.0), None, Some(12));
    observer.sample_process(2000.0, Some(500.0), None, Some(12));
    observer.sample_gpu(1000.0, Some(2.0), Some(10 << 20), Some(1 << 30));
    observer.sample_gpu(2000.0, Some(100.0), Some(10 << 20), Some(1 << 30));
    let ok = c.call(
        "assert_perf",
        args(&[
            ("max_frame_ms_p95", n(20.0)),
            ("max_cpu_percent", n(80.0)),
            ("max_threads", n(20.0)),
            ("max_gpu_busy_percent", n(50.0)),
        ]),
    );
    assert!(!is_error(&ok), "{}", text(&ok));
    let said = text(&ok);
    assert!(said.contains("p95 of 40 frame"), "{said}");
    assert!(said.contains("max_cpu_percent 50.0"), "{said}");
    assert!(said.contains("max_threads 12"), "{said}");
    for (limit, value, what) in [
        ("max_cpu_percent", 40.0, "50.0 > 40"),
        ("max_threads", 8.0, "12 > 8"),
        ("max_gpu_busy_percent", 5.0, "10.0 > 5"),
    ] {
        let r = c.call("assert_perf", args(&[(limit, n(value))]));
        assert!(is_error(&r), "{limit}: {}", text(&r));
        assert!(text(&r).contains(what), "{limit}: {}", text(&r));
    }
    // No number recorded is an error, not a pass.
    observer.reset();
    let r = c.call("assert_perf", args(&[("max_cpu_percent", n(8.0))]));
    assert!(
        is_error(&r) && text(&r).contains("no cpu"),
        "{}",
        text(&r)
    );
    observer.set_enabled(false);
    observer.reset();
    Ok(())
}

/// Memory growth and frames drawn at rest are measured between two points:
/// `mark: true` is the first.
#[test]
fn assert_perf_measures_growth_and_frames_between_two_points() -> Result<(), McpError> {
    let _alone = OBSERVER_TESTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let observer = iron_engine_runtime::observe::global();
    let mut c = Client::new(dev()?);
    observer.set_enabled(true);
    observer.reset();
    draw_frames(10, 8.0);
    // Without a mark there is nothing to measure from.
    for limit in ["max_rss_growth_mib", "max_frames_since_mark"] {
        let r = c.call("assert_perf", args(&[(limit, n(1.0))]));
        assert!(is_error(&r), "{limit}: {}", text(&r));
        assert!(text(&r).contains("mark"), "{limit}: {}", text(&r));
    }
    let marked = c.call("assert_perf", args(&[("mark", Json::Bool(true))]));
    assert!(!is_error(&marked), "{}", text(&marked));
    assert!(text(&marked).contains("marked"), "{}", text(&marked));
    // Five frames drawn since: a screen at rest draws none.
    draw_frames(5, 8.0);
    let ok = c.call("assert_perf", args(&[("max_frames_since_mark", n(5.0))]));
    assert!(!is_error(&ok), "{}", text(&ok));
    assert!(
        text(&ok).contains("frames_since_mark 5 <= 5 (drawn since the mark)"),
        "{}",
        text(&ok)
    );
    let over = c.call("assert_perf", args(&[("max_frames_since_mark", n(4.0))]));
    assert!(is_error(&over), "{}", text(&over));
    assert!(text(&over).contains("5 > 4"), "{}", text(&over));
    // Memory: 64 MiB touched after the mark. Not every system tells its
    // memory (the browser does not): then the answer says so.
    if iron_platform_detect::shared()
        .process
        .resident_bytes()
        .is_some()
    {
        c.call("assert_perf", args(&[("mark", Json::Bool(true))]));
        let held = std::hint::black_box(vec![1u8; 64 << 20]);
        let grew = c.call("assert_perf", args(&[("max_rss_growth_mib", n(1.0))]));
        assert!(is_error(&grew), "{}", text(&grew));
        assert!(
            text(&grew).contains("max_rss_growth_mib"),
            "{}",
            text(&grew)
        );
        let fine = c.call("assert_perf", args(&[("max_rss_growth_mib", n(4000.0))]));
        assert!(!is_error(&fine), "{}", text(&fine));
        drop(held);
    }
    observer.set_enabled(false);
    observer.reset();
    Ok(())
}

/// `wait_for_idle` only said "still animating".
#[test]
fn wait_for_idle_says_what_held_the_rest() -> Result<(), McpError> {
    let _alone = IDLE_TESTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut c = Client::new(dev()?);
    c.host.animating = true;
    let r = c.call_within(
        "wait_for_idle",
        args(&[("max_frames", n(3.0)), ("quiet_frames", n(2.0))]),
        8,
    );
    assert!(is_error(&r), "{}", text(&r));
    let said = text(&r);
    assert!(said.contains("still animating after 3 frame"), "{said}");
    assert!(said.contains("held by"), "{said}");
    // Nothing listed holds it: the host owes a frame (a settle frame, a
    // timer, an animation outside the registry).
    assert!(said.contains("owes a frame"), "{said}");
    Ok(())
}

/// A job on the I/O queue is named, with the queue.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wait_for_idle_names_the_queue_that_has_work() -> Result<(), McpError> {
    let _alone = IDLE_TESTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let (started_tx, started) = std::sync::mpsc::channel::<()>();
    let job = iron_engine_runtime::conductor::spawn_blocking(
        "r64-idle-probe",
        move || {
            let _ = started_tx.send(());
            let _ = wait.recv();
        },
        || {},
    );
    assert!(job.is_ok());
    let _ = started.recv();
    let mut c = Client::new(dev()?);
    c.host.animating = true;
    let r = c.call_within("wait_for_idle", args(&[("max_frames", n(2.0))]), 8);
    let _ = release.send(());
    // The queue is empty again before the next idle test takes its
    // turn. Released and still counted as running for a moment, the job
    // was seen by `wait_for_idle_says_what_held_the_rest` under load
    // ("io queue: 0 queued, 1 running" instead of "owes a frame").
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        let io = iron_engine_runtime::conductor::executor_stats().io;
        if io.queued == 0 && io.running == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(is_error(&r), "{}", text(&r));
    assert!(text(&r).contains("io queue"), "{}", text(&r));
    assert!(!text(&r).contains("owes a frame"), "{}", text(&r));
    Ok(())
}

/// The captures say how long they took and how big the answer is.
#[test]
fn a_capture_tells_the_time_it_took_and_the_bytes() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.server.set_baseline_dir(None);
    let reply = c.call("capture_screenshot", Json::Null);
    assert!(!is_error(&reply), "{}", text(&reply));
    let note = text(&reply);
    assert!(note.contains("4x2 px"), "{note}");
    assert!(note.contains("captured in "), "{note}");
    assert!(note.contains("encoded in "), "{note}");
    let data = image_data(&reply);
    let padding = data.bytes().rev().take_while(|b| *b == b'=').count();
    let png_bytes = data.len() / 4 * 3 - padding;
    assert!(
        note.contains(&format!("{png_bytes} bytes")),
        "the PNG is {png_bytes} bytes: {note}"
    );
    Ok(())
}

/// The idle checks share one fake host; tests that need the global executors
/// quiet or busy take turns.
static IDLE_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn png_size(base64: &str) -> Option<(u32, u32)> {
    let mut bytes = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for ch in base64.bytes() {
        let v = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((acc >> bits) as u8);
        }
        if bytes.len() >= 24 {
            break;
        }
    }
    let word = |at: usize| {
        bytes
            .get(at..at + 4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_be_bytes)
    };
    Some((word(16)?, word(20)?))
}

fn image_data(reply: &Json) -> String {
    reply
        .get("result")
        .and_then(|r| r.get("content"))
        .and_then(Json::as_array)
        .and_then(|c| {
            c.iter()
                .find_map(|c| c.get("data").and_then(Json::as_str).map(str::to_owned))
        })
        .unwrap_or_default()
}

/// A5: a script step and the capture resource took the window capture of the
/// system; only the direct tool call read the GPU copy.
#[test]
fn captures_read_the_gpu_copy_on_every_path() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.server.set_baseline_dir(None);
    c.host.gpu_px = Some((6, 3));
    let direct = c.call("capture_screenshot", Json::Null);
    assert_eq!(png_size(&image_data(&direct)), Some((6, 3)), "direct");
    let scripted = run_script(&mut c, vec![step("capture_screenshot", Json::Null)], 8);
    assert!(!is_error(&scripted), "{}", text(&scripted));
    assert!(
        text(&scripted).contains("6x3 px"),
        "the script used the window capture: {}",
        text(&scripted)
    );
    c.send(
        "resources/read",
        Json::object([("uri", Json::str("iron://ui/capture.png"))]),
    );
    for _ in 0..8 {
        if !c.replies.borrow().is_empty() {
            break;
        }
        c.frame();
    }
    let reply = c.replies.borrow_mut().pop().unwrap_or_default();
    let reply = Json::parse(&reply).unwrap_or(Json::Null);
    let blob = reply
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(Json::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("blob"))
        .and_then(Json::as_str)
        .unwrap_or_default();
    assert_eq!(
        png_size(blob),
        Some((6, 3)),
        "resource: {}",
        reply.to_text()
    );
    Ok(())
}
