//! The `inspect_*` tools over an in-process MCP client: listing, the tree in
//! text and JSON (passwords masked), the audit, the pick by point and the
//! idle check against the frame counters of a fake host.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::security::SecurityProfile;
use iron_engine_core::core::accessibility::SemanticAction;
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibilityTree, AccessibleNode};
use iron_engine_core::core::diagnostics::FrameCounters;
use iron_engine_core::core::widget::WidgetId;
use iron_engine_core::layout::engine::LayoutRect;
use iron_mcp::json::Json;
use iron_mcp::server::McpCaptureError;
use iron_mcp::{AppHooks, McpConfig, McpError, McpHost, McpServer};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct FakeHost {
    counters: Option<FrameCounters>,
    /// What the fake frame painted, when a test gives it.
    samples: Option<iron_engine_core::inspector::SceneSamples>,
}

impl McpHost for FakeHost {
    fn scene_samples(&self) -> Option<iron_engine_core::inspector::SceneSamples> {
        self.samples.clone()
    }
    fn dispatch_action(&mut self, _action: &SemanticAction) -> bool {
        true
    }
    fn inject_key(&mut self, _key_code: u32, _ctrl: bool) -> bool {
        true
    }
    fn inject_text(&mut self, _text: String) -> bool {
        true
    }
    fn request_frame(&mut self) {}
    fn theme_json(&self) -> Json {
        Json::object([("dark", Json::Bool(false))])
    }
    fn capture_rgba(&mut self) -> Result<(u32, u32, Vec<u8>), McpCaptureError> {
        Ok((1, 1, vec![0, 0, 0, 255]))
    }
    fn telemetry_json(&self) -> Option<String> {
        None
    }
    fn frame_counters(&self) -> Option<FrameCounters> {
        self.counters
    }
}

fn tree() -> AccessibilityTree {
    let mut t = AccessibilityTree::new();
    t.insert_node(
        AccessibleNode::new(
            WidgetId(1),
            AccessibilityRole::Window,
            LayoutRect::new(0.0, 0.0, 400.0, 300.0),
        )
        .with_label("App"),
        None,
    );
    t.insert_node(
        AccessibleNode::new(
            WidgetId(2),
            AccessibilityRole::Button,
            LayoutRect::new(10.0, 10.0, 100.0, 48.0),
        )
        .with_label("Save")
        .with_focusable(true),
        Some(WidgetId(1)),
    );
    t.insert_node(
        AccessibleNode::new(
            WidgetId(3),
            AccessibilityRole::Button,
            LayoutRect::new(120.0, 10.0, 24.0, 24.0),
        )
        .with_focusable(true),
        Some(WidgetId(1)),
    );
    t.insert_node(
        AccessibleNode::new(
            WidgetId(4),
            AccessibilityRole::TextField,
            LayoutRect::new(10.0, 100.0, 200.0, 48.0),
        )
        .with_label("Password")
        .with_value("hunter2")
        .with_password(true)
        .with_focusable(true),
        Some(WidgetId(1)),
    );
    t
}

/// Client side: sends requests, collects replies.
struct Client {
    server: McpServer,
    host: FakeHost,
    replies: Rc<RefCell<Vec<String>>>,
    next: u64,
}

impl Client {
    fn new(config: McpConfig) -> Self {
        Self {
            server: McpServer::new(config, AppHooks::default()),
            host: FakeHost::default(),
            replies: Rc::default(),
            next: 1,
        }
    }
    fn send(&mut self, method: &str, params: Json) {
        let id = self.next;
        self.next += 1;
        let text = Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::Number(id as f64)),
            ("method", Json::str(method)),
            ("params", params),
        ])
        .to_text();
        let replies = self.replies.clone();
        self.server.handle_text(
            &mut self.host,
            &text,
            Box::new(move |r| replies.borrow_mut().push(r)),
        );
    }
    fn frame(&mut self) {
        self.server.on_frame(&tree());
        self.server.process_pending(&mut self.host);
    }
    fn take(&mut self) -> Vec<Json> {
        self.replies
            .borrow_mut()
            .drain(..)
            .filter(|r| !r.is_empty())
            .map(|r| Json::parse(&r).unwrap_or(Json::Null))
            .collect()
    }
    /// Sends one tools/call, gives it one frame, and returns its reply.
    fn call(&mut self, tool: &str, args: Json) -> Json {
        self.send(
            "tools/call",
            Json::object([("name", Json::str(tool)), ("arguments", args)]),
        );
        self.frame();
        self.take().pop().unwrap_or(Json::Null)
    }
}

fn initialized(config: McpConfig) -> Client {
    let mut c = Client::new(config);
    c.send(
        "initialize",
        Json::object([("protocolVersion", Json::str("2025-03-26"))]),
    );
    c.take();
    c
}

fn result_text(reply: &Json) -> String {
    reply
        .get("result")
        .and_then(|r| r.get("content"))
        .and_then(Json::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("text"))
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn error_text(reply: &Json) -> String {
    let text = reply.get("error").map(Json::to_text);
    text.unwrap_or_else(|| result_text(reply))
}

fn is_error(reply: &Json) -> bool {
    reply
        .get("result")
        .and_then(|r| r.get("isError"))
        .and_then(Json::as_bool)
        .unwrap_or(true)
}

fn allowed_profile() -> SecurityProfile {
    SecurityProfile {
        mcp_allowed: true,
        ..SecurityProfile::default()
    }
}

fn point(x: f64, y: f64) -> Json {
    Json::object([("x", Json::Number(x)), ("y", Json::Number(y))])
}

#[test]
fn tools_list_includes_inspect_tools() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?;
    let mut c = initialized(config);
    c.send("tools/list", Json::Null);
    let names: Vec<String> = c
        .take()
        .first()
        .and_then(|r| r.get("result"))
        .and_then(|r| r.get("tools"))
        .and_then(Json::as_array)
        .map(|tools| {
            tools
                .iter()
                .filter_map(|t| t.get("name").and_then(Json::as_str))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    for name in [
        "inspect_tree",
        "inspect_audit",
        "inspect_pick",
        "inspect_idle",
    ] {
        assert!(names.iter().any(|n| n == name), "missing {name}: {names:?}");
    }
    Ok(())
}

#[test]
fn inspect_tree_text_and_json() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?;
    let mut c = initialized(config);
    let text = result_text(&c.call("inspect_tree", Json::Null));
    assert!(text.contains("Button #2"), "{text}");
    assert!(text.contains("Save"), "{text}");
    assert!(!text.contains("hunter2"), "password leaked: {text}");

    let json = result_text(&c.call(
        "inspect_tree",
        Json::object([("format", Json::str("json"))]),
    ));
    assert!(json.starts_with("{\"revision\":1,\"nodes\":["), "{json}");
    assert!(!json.contains("hunter2"), "password leaked: {json}");
    Ok(())
}

#[test]
fn inspect_audit_finds_unlabeled_small_button() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?;
    let mut c = initialized(config);
    let text = result_text(&c.call("inspect_audit", Json::Null));
    assert!(text.contains("missing-label #3"), "{text}");
    assert!(text.contains("small-target #3"), "{text}");
    Ok(())
}

/// With the colours of the frame, inspect_audit adds the contrast rules:
/// grey text on white (3:1) and a pale border (1.5:1).
#[test]
fn inspect_audit_reports_low_contrast_from_the_frame() -> Result<(), McpError> {
    use iron_engine_core::inspector::{
        estimate_text_rect, MarkKind, MarkSample, Rect, SceneSamples, TextSample,
    };
    let config = McpConfig::from_profile(&allowed_profile())?;
    let mut c = initialized(config);
    let text = result_text(&c.call("inspect_audit", Json::Null));
    assert!(
        !text.contains("low-contrast"),
        "no colours, no contrast rule: {text}"
    );
    c.host.samples = Some(SceneSamples {
        base: [1.0; 3],
        painted: Vec::new(),
        unread: Vec::new(),
        texts: vec![TextSample {
            text: "Weak".into(),
            rect: estimate_text_rect("Weak", 10.0, 30.0, 12),
            size_pt: 12,
            weight: 400,
            color: [0.3, 0.3, 0.3, 1.0],
        }],
        marks: vec![MarkSample {
            rect: Rect {
                x: 10.0,
                y: 10.0,
                width: 60.0,
                height: 30.0,
            },
            color: [0.65, 0.65, 0.65, 1.0],
            kind: MarkKind::Border,
        }],
    });
    let text = result_text(&c.call("inspect_audit", Json::Null));
    assert!(text.contains("low-contrast-text"), "{text}");
    assert!(text.contains("low-contrast-nontext"), "{text}");
    Ok(())
}

/// The audit reads the tree: content past the edge of a scroll area is there
/// to scroll to, and only what no scrolling reaches is outside.
#[test]
fn inspect_audit_knows_what_scrolls() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?;
    let mut c = initialized(config);
    let mut t = tree();
    let node = |id, role, y| {
        AccessibleNode::new(WidgetId(id), role, LayoutRect::new(0.0, y, 200.0, 48.0))
            .with_label(format!("n{id}"))
    };
    let mut list = node(5, AccessibilityRole::Group, 200.0);
    list.scroll = Some(iron_engine_core::core::accessibility::AccessibleScroll {
        y_max: 300.0,
        ..Default::default()
    });
    t.insert_node(list, Some(WidgetId(1)));
    for (id, y) in [(6, 400.0), (7, 900.0)] {
        t.insert_node(node(id, AccessibilityRole::Button, y), Some(WidgetId(5)));
    }
    c.send(
        "tools/call",
        Json::object([("name", Json::str("inspect_audit"))]),
    );
    c.server.on_frame(&t);
    c.server.process_pending(&mut c.host);
    let text = result_text(&c.take().pop().unwrap_or(Json::Null));
    assert!(!text.contains("outside-parent #6"), "{text}");
    assert!(text.contains("outside-parent #7"), "{text}");
    Ok(())
}

#[test]
fn inspect_pick_returns_deepest_node() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?;
    let mut c = initialized(config);

    let reply = c.call("inspect_pick", point(20.0, 20.0));
    assert!(!is_error(&reply), "{reply:?}");
    let text = result_text(&reply);
    assert!(text.contains("Button #2"), "{text}");
    assert!(text.contains("path: Window#1 > Button#2"), "{text}");

    let reply = c.call("inspect_pick", point(130.0, 15.0));
    assert!(!is_error(&reply), "{reply:?}");
    assert!(result_text(&reply).contains("missing-label"));

    let reply = c.call("inspect_pick", point(900.0, 900.0));
    assert!(is_error(&reply), "{reply:?}");
    assert!(result_text(&reply).contains("no visible node"), "{reply:?}");
    Ok(())
}

#[test]
fn inspect_idle_without_diagnostics_is_an_error() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?;
    let mut c = initialized(config);
    let reply = c.call(
        "inspect_idle",
        Json::object([("action", Json::str("start"))]),
    );
    assert!(is_error(&reply), "{reply:?}");
    assert!(error_text(&reply).contains("diagnostics"), "{reply:?}");
    Ok(())
}

#[test]
fn inspect_idle_reports_moved_counters() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?;
    let mut c = initialized(config);
    c.host.counters = Some(FrameCounters::default());

    // stop without start is an error.
    let reply = c.call(
        "inspect_idle",
        Json::object([("action", Json::str("stop"))]),
    );
    assert!(is_error(&reply), "{reply:?}");
    assert!(error_text(&reply).contains("start"), "{reply:?}");

    // Counters move between start and stop.
    let reply = c.call(
        "inspect_idle",
        Json::object([("action", Json::str("start"))]),
    );
    assert!(!is_error(&reply), "{reply:?}");
    let mut moved = c.host.counters.unwrap_or_default();
    moved.frames = 2;
    moved.work.layout_calls = 3;
    c.host.counters = Some(moved);
    let reply = c.call(
        "inspect_idle",
        Json::object([("action", Json::str("stop"))]),
    );
    assert!(!is_error(&reply), "{reply:?}");
    let text = result_text(&reply);
    assert!(text.contains("frames +2"), "{text}");
    assert!(text.contains("layout_calls +3"), "{text}");

    // Unchanged counters: nothing moved.
    let reply = c.call(
        "inspect_idle",
        Json::object([("action", Json::str("start"))]),
    );
    assert!(!is_error(&reply), "{reply:?}");
    let reply = c.call(
        "inspect_idle",
        Json::object([("action", Json::str("stop"))]),
    );
    assert!(!is_error(&reply), "{reply:?}");
    assert!(result_text(&reply).contains("idle: no work"), "{reply:?}");
    Ok(())
}

/// With `expect_rest`, a stop over an interval in which the app drew
/// frames of its own is an error; an interval at rest still passes.
#[test]
fn inspect_idle_expect_rest_fails_when_the_app_drew() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?;
    let mut c = initialized(config);
    c.host.counters = Some(FrameCounters::default());
    let stop = || {
        Json::object([
            ("action", Json::str("stop")),
            ("expect_rest", Json::Bool(true)),
        ])
    };

    let reply = c.call(
        "inspect_idle",
        Json::object([("action", Json::str("start"))]),
    );
    assert!(!is_error(&reply), "{reply:?}");
    let reply = c.call("inspect_idle", stop());
    assert!(!is_error(&reply), "{reply:?}");

    let reply = c.call(
        "inspect_idle",
        Json::object([("action", Json::str("start"))]),
    );
    assert!(!is_error(&reply), "{reply:?}");
    let mut moved = c.host.counters.unwrap_or_default();
    moved.frames += 2;
    c.host.counters = Some(moved);
    let reply = c.call("inspect_idle", stop());
    assert!(is_error(&reply), "{reply:?}");
    assert!(error_text(&reply).contains("not at rest"), "{reply:?}");
    Ok(())
}
#[test]
fn observe_tools_snapshot_trace_and_control() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?.with_tools([
        "observe_snapshot",
        "observe_trace",
        "observe_control",
    ]);
    let mut c = initialized(config);
    let reply = c.call(
        "observe_control",
        Json::object([("enabled", Json::Bool(true)), ("tracing", Json::Bool(true))]),
    );
    assert!(!is_error(&reply), "{reply:?}");
    let snap = result_text(&c.call("observe_snapshot", Json::Null));
    assert!(snap.contains("iron-observe/1"), "{snap}");
    assert!(snap.contains("guardian"), "{snap}");
    let trace = result_text(&c.call("observe_trace", Json::Null));
    assert!(trace.contains("traceEvents"), "{trace}");
    Ok(())
}
