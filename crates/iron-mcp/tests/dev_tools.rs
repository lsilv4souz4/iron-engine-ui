//! The internal authorization lock (scopes, session expiry, call rate) and
//! the development tools: capture and comparison, wait_for, assert,
//! run_script, environment, logs, guardian report, hover and drag.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::security::{AuditKind, SecurityProfile};
use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibilityTree, AccessibleNode, AccessibleToggled, SemanticAction,
};
use iron_engine_core::core::widget::WidgetId;
use iron_engine_core::layout::engine::LayoutRect;
use iron_mcp::json::Json;
use iron_mcp::server::McpCaptureError;
use iron_mcp::{
    AppHooks, EnvironmentChange, McpConfig, McpError, McpHost, McpServer, PointerInput, Scope,
    ScopeSet,
};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct FakeHost {
    clicks: usize,
    pointer: Vec<(PointerInput, f32, f32)>,
    env: Vec<EnvironmentChange>,
    sizes: Vec<(f32, f32)>,
    /// 4x2 window; the test paints it.
    pixels: Vec<u8>,
    /// The app is in the background: no frames.
    background: bool,
    /// Keys and text in the order they arrived.
    input: Vec<String>,
}

impl McpHost for FakeHost {
    fn dispatch_action(&mut self, action: &SemanticAction) -> bool {
        if matches!(action, SemanticAction::Click(_)) {
            self.clicks += 1;
        }
        true
    }
    fn inject_key(&mut self, code: u32, ctrl: bool) -> bool {
        self.input.push(format!("key {code} {ctrl}"));
        true
    }
    fn inject_text(&mut self, text: String) -> bool {
        self.input.push(format!("text {text}"));
        true
    }
    fn request_frame(&mut self) {}
    fn theme_json(&self) -> Json {
        Json::Null
    }
    fn capture_rgba(&mut self) -> Result<(u32, u32, Vec<u8>), McpCaptureError> {
        if self.pixels.is_empty() {
            self.pixels = vec![10; 4 * 2 * 4];
        }
        Ok((4, 2, self.pixels.clone()))
    }
    fn telemetry_json(&self) -> Option<String> {
        None
    }
    fn inject_pointer(&mut self, input: PointerInput, x: f32, y: f32) -> bool {
        self.pointer.push((input, x, y));
        true
    }
    fn set_environment(&mut self, change: &EnvironmentChange) -> Result<String, String> {
        self.env.push(change.clone());
        Ok("changed".to_owned())
    }
    fn resize_window(&mut self, width: f32, height: f32) -> bool {
        self.sizes.push((width, height));
        true
    }
    fn draws_frames(&self) -> bool {
        !self.background
    }
}

fn node(id: u64, role: AccessibilityRole, label: &str, x: f32) -> AccessibleNode {
    AccessibleNode::new(WidgetId(id), role, LayoutRect::new(x, 0.0, 2.0, 2.0)).with_label(label)
}

fn base_tree() -> AccessibilityTree {
    let mut t = AccessibilityTree::new();
    t.insert_node(node(1, AccessibilityRole::Window, "App", 0.0), None);
    t.insert_node(
        node(2, AccessibilityRole::Button, "Save", 0.0).with_focusable(true),
        Some(WidgetId(1)),
    );
    t.insert_node(
        node(3, AccessibilityRole::TextField, "Password", 2.0)
            .with_value("hunter2")
            .with_password(true),
        Some(WidgetId(1)),
    );
    t.insert_node(
        node(4, AccessibilityRole::TextField, "Name", 2.0).with_value("Ana Lima"),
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
            tree: base_tree(),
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
    fn reply(&mut self) -> Option<Json> {
        let text = self.replies.borrow_mut().pop()?;
        Json::parse(&text).ok()
    }
    /// Sends a call and runs frames until it answers (at most `frames`).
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
        self.reply().unwrap_or(Json::Null)
    }
    fn call(&mut self, tool: &str, args: Json) -> Json {
        self.call_within(tool, args, 1)
    }
}

fn content(reply: &Json) -> Vec<Json> {
    reply
        .get("result")
        .and_then(|r| r.get("content"))
        .and_then(Json::as_array)
        .map(<[Json]>::to_vec)
        .unwrap_or_default()
}

fn text(reply: &Json) -> String {
    content(reply)
        .iter()
        .rev()
        .find_map(|c| c.get("text").and_then(Json::as_str).map(str::to_owned))
        .unwrap_or_default()
}

fn is_error(reply: &Json) -> bool {
    reply
        .get("result")
        .and_then(|r| r.get("isError"))
        .and_then(Json::as_bool)
        .unwrap_or(true)
}

fn profile() -> SecurityProfile {
    SecurityProfile {
        mcp_allowed: true,
        ..SecurityProfile::default()
    }
}

fn dev() -> Result<McpConfig, McpError> {
    Ok(McpConfig::development(&profile())?.with_rate_limit(None))
}

fn args(pairs: &[(&str, Json)]) -> Json {
    Json::object(pairs.iter().cloned())
}

#[test]
fn scopes_lock_tools_even_when_they_are_listed() -> Result<(), McpError> {
    // Listed but outside the granted scopes: refused and audited.
    let config = McpConfig::from_profile(&profile())?.with_tools(["click", "read_value"]);
    let audit = config.audit.clone();
    let mut c = Client::new(config);
    assert!(is_error(
        &c.call("click", args(&[("label", Json::str("Save"))]))
    ));
    assert_eq!(c.host.clicks, 0);
    assert!(!is_error(
        &c.call("read_value", args(&[("id", Json::Number(2.0))]))
    ));
    assert!(audit
        .entries()
        .iter()
        .any(|e| e.kind == AuditKind::McpCallDenied && e.subject.contains("click")));
    // tools/list shows only what the scopes reach.
    c.send("tools/list", Json::Null);
    let list = c.reply().unwrap_or(Json::Null).to_text();
    assert!(list.contains("read_value") && !list.contains("\"click\""));

    // Development grants every scope; narrowing it locks again.
    let config = dev()?.with_scopes(ScopeSet::of([Scope::Read]));
    assert!(config.is_allowed("assert") && !config.is_allowed("set_environment"));
    assert!(dev()?.is_allowed("set_environment") && dev()?.is_allowed("drag"));
    Ok(())
}

#[test]
fn capture_scope_follows_capture_protection() -> Result<(), McpError> {
    let protected = SecurityProfile {
        capture_protection: true,
        ..profile()
    };
    let config = McpConfig::development(&protected)?;
    assert!(!config.is_allowed("capture_screenshot"));
    assert!(!config.scopes.contains(Scope::Capture));
    Ok(())
}

#[test]
fn expired_sessions_and_fast_clients_are_refused() -> Result<(), McpError> {
    let mut c = Client::new(dev()?.with_session_ttl(std::time::Duration::ZERO));
    let reply = c.call("read_value", args(&[("id", Json::Number(2.0))]));
    assert!(is_error(&reply) && text(&reply).contains("expired"));

    let mut c = Client::new(dev()?.with_rate_limit(Some(1)));
    assert!(!is_error(
        &c.call("read_value", args(&[("id", Json::Number(2.0))]))
    ));
    let reply = c.call("read_value", args(&[("id", Json::Number(2.0))]));
    assert!(is_error(&reply) && text(&reply).contains("rate limit"));
    assert!(c.server.stats().denied >= 1);
    Ok(())
}

/// A fixed baseline: the first run records it in the folder, a later
/// server (another run of the app) compares with the file.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "no files in the browser")]
fn a_missing_baseline_is_recorded_once_and_compared_after() -> Result<(), McpError> {
    let dir = std::env::temp_dir().join(format!("iron-fixed-baselines-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut c = Client::new(dev()?);
    c.server.set_baseline_dir(Some(dir.clone()));
    let first = c.call(
        "capture_compare",
        args(&[
            ("baseline", Json::str("home-light")),
            ("record_missing", Json::Bool(true)),
        ]),
    );
    assert!(!is_error(&first), "{}", text(&first));
    assert!(text(&first).contains("recorded"), "{}", text(&first));
    assert!(dir.join("home-light.png").is_file());
    // Without record_missing a missing baseline still fails.
    let missing = c.call("capture_compare", args(&[("baseline", Json::str("other"))]));
    assert!(is_error(&missing));
    // Another run: the file is the baseline, and a change fails.
    let mut c = Client::new(dev()?);
    c.server.set_baseline_dir(Some(dir.clone()));
    let same = c.call(
        "capture_compare",
        args(&[
            ("baseline", Json::str("home-light")),
            ("record_missing", Json::Bool(true)),
        ]),
    );
    assert!(
        !is_error(&same) && !text(&same).contains("recorded"),
        "{}",
        text(&same)
    );
    c.host.pixels[4 * 5] = 200;
    let changed = c.call(
        "capture_compare",
        args(&[
            ("baseline", Json::str("home-light")),
            ("record_missing", Json::Bool(true)),
        ]),
    );
    assert!(is_error(&changed), "{}", text(&changed));
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn screenshots_of_window_and_node_and_visual_comparison() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    // Memory only: the development default would leave PNG files in this
    // crate's `target/mcp-baselines` on every run.
    c.server.set_baseline_dir(None);
    let reply = c.call(
        "capture_screenshot",
        args(&[("baseline", Json::str("inicio"))]),
    );
    let parts = content(&reply);
    assert_eq!(
        parts[0].get("mimeType").and_then(Json::as_str),
        Some("image/png")
    );
    assert!(text(&reply).contains("4x2"));
    // A node capture is cropped to its bounds (2x2 dp at scale 1).
    let reply = c.call("capture_screenshot", args(&[("label", Json::str("Name"))]));
    assert!(text(&reply).starts_with("2x2"), "{}", text(&reply));

    let same = c.call(
        "capture_compare",
        args(&[("baseline", Json::str("inicio"))]),
    );
    assert!(!is_error(&same), "{}", text(&same));
    // One pixel changes: the comparison fails and boxes it.
    c.host.pixels[4 * 5] = 200;
    let changed = c.call(
        "capture_compare",
        args(&[("baseline", Json::str("inicio"))]),
    );
    assert!(is_error(&changed));
    assert!(
        text(&changed).contains("\"differing_pixels\":1"),
        "{}",
        text(&changed)
    );
    let missing = c.call("capture_compare", args(&[("baseline", Json::str("x"))]));
    assert!(is_error(&missing));
    Ok(())
}

#[test]
fn visual_comparison_ignores_the_area_of_named_nodes() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    // Memory only, as above.
    c.server.set_baseline_dir(None);
    let ignore = || Json::Array(vec![Json::str("Name")]);
    let reply = c.call(
        "capture_screenshot",
        args(&[("baseline", Json::str("base")), ("ignore", ignore())]),
    );
    assert!(!is_error(&reply), "{}", text(&reply));
    // A pixel inside "Name" (x 2..4) changes: ignored.
    c.host.pixels[4 * (4 + 3)] = 200;
    let inside = c.call(
        "capture_compare",
        args(&[("baseline", Json::str("base")), ("ignore", ignore())]),
    );
    assert!(!is_error(&inside), "{}", text(&inside));
    // Without `ignore` the same change counts.
    let plain = c.call("capture_compare", args(&[("baseline", Json::str("base"))]));
    assert!(is_error(&plain));
    // A pixel outside every ignored node still fails.
    c.host.pixels[4 * (4 + 1)] = 200;
    let outside = c.call(
        "capture_compare",
        args(&[("baseline", Json::str("base")), ("ignore", ignore())]),
    );
    assert!(
        is_error(&outside) && text(&outside).contains("\"differing_pixels\":1"),
        "{}",
        text(&outside)
    );
    // A label that names no node is an error, not a silent pass.
    let unknown = c.call(
        "capture_compare",
        args(&[
            ("baseline", Json::str("base")),
            ("ignore", Json::Array(vec![Json::str("Nothing")])),
        ]),
    );
    assert!(is_error(&unknown));
    Ok(())
}

#[test]
fn wait_for_waits_frames_and_assert_checks_now() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    // The node is absent: wait_for keeps waiting while frames come...
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("wait_for")),
            ("arguments", args(&[("label", Json::str("Done"))])),
        ]),
    );
    for _ in 0..3 {
        c.frame();
    }
    assert!(c.replies.borrow().is_empty());
    // ...and answers on the frame where it shows up.
    c.tree.insert_node(
        node(9, AccessibilityRole::CheckBox, "Done", 0.0).with_toggled(AccessibleToggled::True),
        Some(WidgetId(1)),
    );
    c.frame();
    let reply = c.reply().unwrap_or(Json::Null);
    assert!(!is_error(&reply), "{}", text(&reply));

    let gave_up = c.call_within(
        "wait_for",
        args(&[
            ("label", Json::str("Never")),
            ("max_frames", Json::Number(4.0)),
        ]),
        10,
    );
    assert!(is_error(&gave_up) && text(&gave_up).contains("4 frame"));

    let checked = c.call(
        "assert",
        args(&[
            ("label", Json::str("Done")),
            ("state", Json::str("checked")),
        ]),
    );
    assert!(!is_error(&checked));
    let value = c.call(
        "assert",
        args(&[("label", Json::str("Name")), ("value", Json::str("Lima"))]),
    );
    assert!(!is_error(&value));
    let wrong = c.call(
        "assert",
        args(&[("label", Json::str("Name")), ("value", Json::str("Bia"))]),
    );
    assert!(is_error(&wrong) && text(&wrong).contains("Ana Lima"));
    // Password values are never compared (nor shown).
    let secret = c.call(
        "assert",
        args(&[
            ("label", Json::str("Password")),
            ("value", Json::str("hunter")),
        ]),
    );
    assert!(is_error(&secret) && !text(&secret).contains("hunter2"));
    Ok(())
}

fn step(tool: &str, arguments: Json) -> Json {
    Json::object([("tool", Json::str(tool)), ("arguments", arguments)])
}

#[test]
fn scripts_run_one_step_per_frame_under_the_same_lock() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    let steps = Json::Array(vec![
        step("click", args(&[("label", Json::str("Save"))])),
        step("wait_for", args(&[("label", Json::str("Name"))])),
        step(
            "assert",
            args(&[("label", Json::str("Name")), ("value", Json::str("Ana"))]),
        ),
    ]);
    let reply = c.call_within("run_script", args(&[("steps", steps)]), 10);
    assert!(!is_error(&reply), "{}", text(&reply));
    assert!(text(&reply).contains("\"passed\":true"));
    assert_eq!(c.host.clicks, 1);

    // A step outside the scopes fails inside the script, which stops.
    let mut c = Client::new(dev()?.with_scopes(ScopeSet::of([Scope::Read, Scope::Interact])));
    let steps = Json::Array(vec![
        step("set_environment", args(&[("dark", Json::Bool(true))])),
        step("click", args(&[("label", Json::str("Save"))])),
    ]);
    let reply = c.call_within("run_script", args(&[("steps", steps)]), 10);
    assert!(is_error(&reply) && text(&reply).contains("not allowed"));
    assert!(c.host.env.is_empty() && c.host.clicks == 0);

    // No nesting.
    let steps = Json::Array(vec![step("run_script", args(&[]))]);
    let reply = c.call_within("run_script", args(&[("steps", steps)]), 10);
    assert!(is_error(&reply) && text(&reply).contains("inside a script"));
    Ok(())
}

#[test]
fn environment_window_logs_guardian_and_pointer() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    let reply = c.call(
        "set_environment",
        args(&[("dark", Json::Bool(true)), ("locale", Json::str("en-us"))]),
    );
    assert!(!is_error(&reply));
    assert_eq!(c.host.env[0].locale, Some("en-US"));
    assert!(is_error(&c.call(
        "set_environment",
        args(&[("locale", Json::str("xx-YY"))])
    )));
    assert!(!is_error(&c.call(
        "resize_window",
        args(&[
            ("width", Json::Number(360.0)),
            ("height", Json::Number(10.0))
        ]),
    )));
    assert_eq!(c.host.sizes, [(360.0, 200.0)]);

    iron_engine_runtime::observe::global().set_enabled(true);
    iron_engine_runtime::observe::global().log(
        1.0,
        iron_engine_runtime::observe::Severity::Warn,
        "test",
        "warning X".into(),
    );
    let logs = c.call("read_logs", args(&[("min_level", Json::str("warn"))]));
    assert!(text(&logs).contains("warning X"));
    let _ = iron_engine_runtime::guardian::fail(
        iron_engine_runtime::guardian::OwnerId(77),
        "panel",
        "broke",
    );
    assert!(text(&c.call("inspect_cleanup", args(&[]))).contains("broke"));

    assert!(!is_error(
        &c.call("hover", args(&[("label", Json::str("Save"))]))
    ));
    assert_eq!(c.host.pointer[0], (PointerInput::Move, 1.0, 1.0));
    c.host.pointer.clear();
    let drag = c.call(
        "drag",
        args(&[
            (
                "from",
                args(&[("x", Json::Number(0.0)), ("y", Json::Number(0.0))]),
            ),
            ("to", args(&[("label", Json::str("Name"))])),
            ("steps", Json::Number(2.0)),
        ]),
    );
    assert!(!is_error(&drag));
    let kinds: Vec<PointerInput> = c.host.pointer.iter().map(|p| p.0).collect();
    use PointerInput::{Move, Press, Release};
    assert_eq!(kinds, [Move, Press, Move, Move, Release]);
    assert_eq!(c.host.pointer[4], (Release, 3.0, 1.0));
    Ok(())
}

/// `select` finds a list item that takes the activate action (a list
/// with a click handler) by its label; a plain list item is not selectable.
#[test]
fn select_finds_an_activatable_list_item_by_label() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.tree.insert_node(
        node(5, AccessibilityRole::ListItem, "Trip", 4.0)
            .with_focusable(true)
            .with_activatable(true),
        Some(WidgetId(1)),
    );
    c.tree.insert_node(
        node(6, AccessibilityRole::ListItem, "Beach", 4.0).with_focusable(true),
        Some(WidgetId(1)),
    );
    c.frame();
    let reply = c.call("select", args(&[("label", Json::str("Trip"))]));
    assert!(!is_error(&reply), "{}", text(&reply));
    assert_eq!(c.host.clicks, 1);
    assert!(is_error(
        &c.call("select", args(&[("label", Json::str("Beach"))]))
    ));
    assert_eq!(c.host.clicks, 1);
    Ok(())
}

/// In the background no frame comes: calls that wait for one fail at once,
/// and a call already waiting fails at the next request.
#[test]
fn without_frames_waiting_calls_fail_instead_of_hanging() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.host.background = true;
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("wait_for_frame")),
            ("arguments", Json::Null),
        ]),
    );
    let reply = c.reply().unwrap_or(Json::Null);
    assert!(is_error(&reply));
    assert!(text(&reply).contains("no frames"), "{}", text(&reply));

    // Waiting while in front, then the app goes to the background.
    c.host.background = false;
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("wait_for_frame")),
            ("arguments", Json::Null),
        ]),
    );
    assert!(c.reply().is_none(), "waits for a frame");
    c.host.background = true;
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("wait_for_frame")),
            ("arguments", Json::Null),
        ]),
    );
    let replies: Vec<Json> = c
        .replies
        .borrow_mut()
        .drain(..)
        .filter_map(|r| Json::parse(&r).ok())
        .collect();
    assert_eq!(replies.len(), 2, "the waiting call and the new one");
    assert!(replies.iter().all(is_error));
    assert!(!c.server.wants_frames());
    Ok(())
}

/// `type` with `replace` selects all (Ctrl+A) right before the text, after
/// focusing the target; `press_keys` focuses the node it names.
#[test]
fn type_replace_selects_all_before_the_text() -> Result<(), McpError> {
    let mut c = Client::new(dev()?);
    c.frame();
    let reply = c.call(
        "type",
        args(&[
            ("label", Json::str("Name")),
            ("text", Json::str("new")),
            ("replace", Json::Bool(true)),
        ]),
    );
    assert!(!is_error(&reply), "{}", text(&reply));
    assert_eq!(c.host.input, vec!["key 65 true", "text new"]);
    let reply = c.call(
        "press_keys",
        args(&[("label", Json::str("Name")), ("keys", Json::str("Ctrl+A"))]),
    );
    assert!(
        text(&reply).starts_with("pressed Ctrl+A"),
        "{}",
        text(&reply)
    );
    Ok(())
}
