//! Arguments checked against the tool's schema (a call
//! that does not fit never acts, least of all on another target), JSON-RPC
//! structure errors, the protocol eras (2026-07-28 without a session, and
//! the two versions that open with `initialize`), and cancellation.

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
use iron_mcp::{AppHooks, McpConfig, McpHost, McpServer, RequestHeaders};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Default)]
struct FakeHost {
    actions: Vec<SemanticAction>,
    frames_requested: usize,
}

impl McpHost for FakeHost {
    fn dispatch_action(&mut self, action: &SemanticAction) -> bool {
        self.actions.push(action.clone());
        true
    }
    fn inject_key(&mut self, _key_code: u32, _ctrl: bool) -> bool {
        true
    }
    fn inject_text(&mut self, _text: String) -> bool {
        true
    }
    fn request_frame(&mut self) {
        self.frames_requested += 1;
    }
    fn note_inert_request(&mut self) {}
    fn clear_focus(&mut self) {}
    fn frame_counters(&self) -> Option<iron_engine_core::core::diagnostics::FrameCounters> {
        Some(iron_engine_core::core::diagnostics::FrameCounters::default())
    }
    fn theme_json(&self) -> Json {
        Json::object([("dark", Json::Bool(false))])
    }
    fn capture_rgba(&mut self) -> Result<(u32, u32, Vec<u8>), McpCaptureError> {
        Err(McpCaptureError::failed("no capture"))
    }
    fn telemetry_json(&self) -> Option<String> {
        None
    }
}

fn tree() -> AccessibilityTree {
    let r = LayoutRect::new(0.0, 0.0, 10.0, 10.0);
    let mut t = AccessibilityTree::new();
    t.insert_node(
        AccessibleNode::new(WidgetId(1), AccessibilityRole::Window, r).with_label("App"),
        None,
    );
    t.insert_node(
        AccessibleNode::new(WidgetId(2), AccessibilityRole::Button, r)
            .with_label("Save")
            .with_focusable(true),
        Some(WidgetId(1)),
    );
    t.insert_node(
        AccessibleNode::new(WidgetId(7), AccessibilityRole::Button, r)
            .with_label("Delete")
            .with_focusable(true),
        Some(WidgetId(1)),
    );
    t
}

struct Client {
    server: McpServer,
    host: FakeHost,
    replies: Rc<RefCell<Vec<String>>>,
}

fn profile() -> SecurityProfile {
    SecurityProfile {
        mcp_allowed: true,
        ..SecurityProfile::default()
    }
}

// The profile above allows MCP: building the config cannot fail.
#[allow(clippy::unreachable)]
fn config() -> McpConfig {
    McpConfig::from_profile(&profile())
        .map(McpConfig::with_all_tools)
        .unwrap_or_else(|_| unreachable!("profile allows MCP"))
}

#[allow(clippy::unreachable)]
fn dev_config() -> McpConfig {
    McpConfig::development(&profile()).unwrap_or_else(|_| unreachable!("profile allows MCP"))
}

impl Client {
    fn new() -> Self {
        Self::with(config(), AppHooks::default())
    }
    fn with(config: McpConfig, hooks: AppHooks) -> Self {
        Self {
            server: McpServer::new(config, hooks),
            host: FakeHost::default(),
            replies: Rc::default(),
        }
    }
    /// Sends raw text; returns the replies that came at once.
    fn raw(&mut self, text: &str) -> Vec<Json> {
        self.raw_with(text, &RequestHeaders::default(), 0)
    }
    fn raw_with(&mut self, text: &str, headers: &RequestHeaders, ticket: u64) -> Vec<Json> {
        let replies = self.replies.clone();
        self.server.handle_text_with(
            &mut self.host,
            text,
            headers,
            ticket,
            Box::new(move |r| replies.borrow_mut().push(r)),
        );
        self.take()
    }
    fn take(&mut self) -> Vec<Json> {
        self.replies
            .borrow_mut()
            .drain(..)
            .filter(|r| !r.is_empty())
            .map(|r| Json::parse(&r).unwrap_or(Json::Null))
            .collect()
    }
    fn request(&mut self, id: Json, method: &str, params: Json) -> Vec<Json> {
        let text = Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", id),
            ("method", Json::str(method)),
            ("params", params),
        ])
        .to_text();
        self.raw(&text)
    }
    fn frame(&mut self) {
        self.server.on_frame(&tree());
        self.server.process_pending(&mut self.host);
    }
    fn call(&mut self, tool: &str, args: Json) -> Json {
        let mut out = self.request(
            Json::Number(1.0),
            "tools/call",
            Json::object([("name", Json::str(tool)), ("arguments", args)]),
        );
        if out.is_empty() {
            self.frame();
            out = self.take();
        }
        out.pop().unwrap_or(Json::Null)
    }
}

fn obj(text: &str) -> Json {
    Json::parse(text).unwrap_or(Json::Null)
}

fn error_code(reply: &Json) -> Option<i64> {
    reply
        .get("error")
        .and_then(|e| e.get("code"))
        .and_then(Json::as_f64)
        .map(|c| c as i64)
}

fn is_error_result(reply: &Json) -> bool {
    reply
        .get("result")
        .and_then(|r| r.get("isError"))
        .and_then(Json::as_bool)
        .unwrap_or(false)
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

// ----------------------------------------------------------- arguments ----

/// `id` as text used to be ignored and the click went to the label.
#[test]
fn an_id_of_the_wrong_type_is_refused_and_acts_on_nothing() {
    let mut c = Client::new();
    let reply = c.call("click", obj(r#"{"id":"7","label":"Save"}"#));
    assert!(is_error_result(&reply), "{}", reply.to_text());
    let text = result_text(&reply);
    assert!(text.contains("arguments.id must be an integer"), "{text}");
    assert!(text.contains("nothing was done"), "{text}");
    c.frame();
    assert!(
        c.host.actions.is_empty(),
        "the call acted on another target"
    );
}

#[test]
fn unknown_fields_and_missing_required_fields_are_refused() {
    let mut c = Client::new();
    let reply = c.call("type", obj(r#"{"label":"Name","txt":"Ana"}"#));
    let text = result_text(&reply);
    assert!(is_error_result(&reply), "{}", reply.to_text());
    assert!(text.contains("unknown field arguments.txt"), "{text}");
    assert!(text.contains("did you mean \"text\""), "{text}");
    assert!(text.contains("arguments.text is required"), "{text}");
    // The same for a tool with no parameters at all.
    let reply = c.call("wait_for_frame", obj(r#"{"anything":1}"#));
    assert!(is_error_result(&reply), "{}", reply.to_text());
}

#[test]
fn nested_values_and_script_steps_are_checked_too() {
    let mut c = Client::new();
    let reply = c.call("drag", obj(r#"{"from":{"id":"7"},"to":{"label":"Save"}}"#));
    assert!(is_error_result(&reply), "{}", reply.to_text());
    assert!(result_text(&reply).contains("arguments.from.id must be an integer"));
    let reply = c.call(
        "run_script",
        obj(r#"{"steps":[{"tool":"click","arguments":{"label":"Save"}},{"tool":"click","arguments":{"id":"7"}}]}"#),
    );
    assert!(is_error_result(&reply), "{}", reply.to_text());
    assert!(
        result_text(&reply).contains("steps[1] (click).arguments.id"),
        "{}",
        result_text(&reply)
    );
    c.frame();
    assert!(c.host.actions.is_empty(), "no step may run");
}

#[test]
fn a_valid_call_still_runs_and_null_means_not_given() {
    let mut c = Client::new();
    let reply = c.call("click", obj(r#"{"id":2,"label":null}"#));
    assert!(!is_error_result(&reply), "{}", reply.to_text());
    assert_eq!(c.host.actions.len(), 1);
}

#[test]
fn a_refused_call_is_not_put_to_the_user_for_confirmation() {
    let asked = Rc::new(Cell::new(0));
    let seen = asked.clone();
    let hooks = AppHooks {
        on_confirmation: Some(Rc::new(move |_, _| seen.set(seen.get() + 1))),
        ..AppHooks::default()
    };
    let mut c = Client::with(config().with_confirmation(true), hooks);
    let reply = c.call("click", obj(r#"{"id":"7"}"#));
    assert!(is_error_result(&reply), "{}", reply.to_text());
    assert_eq!(asked.get(), 0);
    assert!(c.server.stats().confirmations.is_empty());
}

// ----------------------------------------------------------- structure ----

#[test]
fn a_message_of_the_wrong_shape_gets_the_right_code() {
    let mut c = Client::new();
    let code = |c: &mut Client, text: &str| c.raw(text).first().and_then(error_code);
    assert_eq!(code(&mut c, r#"{"jsonrpc":"2.0","id":1}"#), Some(-32600));
    assert_eq!(
        code(&mut c, r#"{"jsonrpc":"2.0","id":1,"method":5}"#),
        Some(-32600)
    );
    assert_eq!(
        code(&mut c, r#"{"id":1,"method":"tools/list"}"#),
        Some(-32600)
    );
    assert_eq!(
        code(&mut c, r#"{"jsonrpc":"1.0","id":1,"method":"tools/list"}"#),
        Some(-32600)
    );
    assert_eq!(
        code(
            &mut c,
            r#"{"jsonrpc":"2.0","id":{"a":1},"method":"tools/list"}"#
        ),
        Some(-32600)
    );
    assert_eq!(
        code(
            &mut c,
            r#"{"jsonrpc":"2.0","id":null,"method":"tools/list"}"#
        ),
        Some(-32600)
    );
    assert_eq!(
        code(
            &mut c,
            r#"{"jsonrpc":"2.0","id":1.5,"method":"tools/list"}"#
        ),
        Some(-32600)
    );
    assert_eq!(code(&mut c, r#"{"jsonrpc":"2.0"}"#), Some(-32600));
    assert_eq!(
        code(
            &mut c,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":[1]}"#
        ),
        Some(-32602)
    );
    assert_eq!(code(&mut c, "[1,2]"), Some(-32600));
    assert_eq!(code(&mut c, "{not json"), Some(-32700));
    // A client's own response is never answered; a notification neither.
    assert!(c.raw(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#).is_empty());
    assert!(c
        .raw(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
        .is_empty());
}

// -------------------------------------------------------------- eras ----

fn legacy_init(c: &mut Client, version: &str) -> Option<String> {
    c.request(
        Json::Number(1.0),
        "initialize",
        Json::object([("protocolVersion", Json::str(version))]),
    )
    .first()
    .and_then(|r| r.get("result"))
    .and_then(|r| r.get("protocolVersion"))
    .and_then(Json::as_str)
    .map(str::to_owned)
}

#[test]
fn the_legacy_handshake_speaks_two_versions_and_no_longer_the_old_ones() {
    let mut c = Client::new();
    assert_eq!(
        legacy_init(&mut c, "2025-11-25").as_deref(),
        Some("2025-11-25")
    );
    assert_eq!(
        legacy_init(&mut c, "2025-06-18").as_deref(),
        Some("2025-06-18")
    );
    // Not announced any more: the server answers with the newest it has.
    assert_eq!(
        legacy_init(&mut c, "2025-03-26").as_deref(),
        Some("2025-11-25")
    );
    assert_eq!(
        legacy_init(&mut c, "2024-11-05").as_deref(),
        Some("2025-11-25")
    );
    assert!(!iron_mcp::PROTOCOL_VERSIONS.contains(&"2024-11-05"));
    assert!(!iron_mcp::PROTOCOL_VERSIONS.contains(&"2025-03-26"));
}

fn modern_params(extra: Vec<(&str, Json)>) -> Json {
    let mut pairs = vec![(
        "_meta",
        obj(
            r#"{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientInfo":{"name":"t","version":"1"},"io.modelcontextprotocol/clientCapabilities":{}}"#,
        ),
    )];
    pairs.extend(extra);
    Json::object(pairs)
}

#[test]
fn server_discover_needs_no_session() {
    let mut c = Client::new();
    let out = c.request(Json::str("d1"), "server/discover", modern_params(vec![]));
    let result = out[0].get("result").cloned().unwrap_or(Json::Null);
    assert_eq!(
        result.get("resultType").and_then(Json::as_str),
        Some("complete")
    );
    let versions: Vec<&str> = result
        .get("supportedVersions")
        .and_then(Json::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(versions, ["2026-07-28", "2025-11-25", "2025-06-18"]);
    assert!(result.get("capabilities").is_some());
    assert!(result
        .get("_meta")
        .and_then(|m| m.get("io.modelcontextprotocol/serverInfo"))
        .is_some());
    assert!(result.get("ttlMs").is_some() && result.get("cacheScope").is_some());
    // The id of the request comes back as sent.
    assert_eq!(out[0].get("id").and_then(Json::as_str), Some("d1"));
}

#[test]
fn modern_results_carry_result_type_and_the_modern_era_has_no_initialize_or_ping() {
    let mut c = Client::new();
    let out = c.request(Json::Number(2.0), "tools/list", modern_params(vec![]));
    let result = out[0].get("result").cloned().unwrap_or(Json::Null);
    assert_eq!(
        result.get("resultType").and_then(Json::as_str),
        Some("complete")
    );
    assert!(result.get("tools").is_some() && result.get("ttlMs").is_some());
    // A tool call: complete, also when the tool says isError.
    let out = c.request(
        Json::Number(3.0),
        "tools/call",
        modern_params(vec![
            ("name", Json::str("click")),
            ("arguments", obj(r#"{"id":"7"}"#)),
        ]),
    );
    let result = out[0].get("result").cloned().unwrap_or(Json::Null);
    assert_eq!(
        result.get("resultType").and_then(Json::as_str),
        Some("complete")
    );
    assert_eq!(result.get("isError").and_then(Json::as_bool), Some(true));
    for method in ["initialize", "ping"] {
        let out = c.request(Json::Number(4.0), method, modern_params(vec![]));
        assert_eq!(error_code(&out[0]), Some(-32601), "{method}");
    }
    // The same methods still work for a legacy client (no `_meta`).
    assert!(
        c.request(Json::Number(5.0), "ping", Json::object::<&str>([]))[0]
            .get("result")
            .is_some()
    );
}

#[test]
fn a_modern_request_without_its_metadata_is_invalid_params() {
    let mut c = Client::new();
    let no_caps = Json::object([(
        "_meta",
        obj(r#"{"io.modelcontextprotocol/protocolVersion":"2026-07-28"}"#),
    )]);
    let out = c.request(Json::Number(1.0), "tools/list", no_caps);
    assert_eq!(error_code(&out[0]), Some(-32602), "{}", out[0].to_text());
}

#[test]
fn an_unsupported_version_lists_the_supported_ones() {
    let mut c = Client::new();
    let params = Json::object([(
        "_meta",
        obj(
            r#"{"io.modelcontextprotocol/protocolVersion":"1900-01-01","io.modelcontextprotocol/clientCapabilities":{}}"#,
        ),
    )]);
    let out = c.request(Json::Number(1.0), "tools/list", params);
    assert_eq!(error_code(&out[0]), Some(-32022));
    let data = out[0]
        .get("error")
        .and_then(|e| e.get("data"))
        .cloned()
        .unwrap_or(Json::Null);
    assert_eq!(
        data.get("requested").and_then(Json::as_str),
        Some("1900-01-01")
    );
    assert!(data
        .get("supported")
        .and_then(Json::as_array)
        .is_some_and(|s| s.iter().any(|v| v.as_str() == Some("2026-07-28"))));
    // The same through the header, as a transport hands it over.
    let headers = RequestHeaders {
        protocol_version: Some("1900-01-01".to_owned()),
        http: true,
        ..Default::default()
    };
    let out = c.raw_with(
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
        &headers,
        0,
    );
    assert_eq!(error_code(&out[0]), Some(-32022));
}

#[test]
fn a_missing_resource_is_32002_before_the_modern_era_and_invalid_params_in_it() {
    let mut c = Client::new();
    let out = c.request(
        Json::Number(1.0),
        "resources/read",
        Json::object([("uri", Json::str("iron://ui/nothing"))]),
    );
    assert_eq!(error_code(&out[0]), Some(-32002));
    let out = c.request(
        Json::Number(2.0),
        "resources/read",
        modern_params(vec![("uri", Json::str("iron://ui/nothing"))]),
    );
    assert_eq!(error_code(&out[0]), Some(-32602));
}

#[test]
fn a_refusal_by_rate_or_a_read_failure_is_not_resource_not_found() {
    // capture_rgba fails in the fake host: the resource exists.
    // The capture waits for a frame, so the answer may come after
    // a few: the code is the same as an immediate read's.
    let mut c = Client::with(dev_config(), AppHooks::default());
    let mut out = c.request(
        Json::Number(1.0),
        "resources/read",
        Json::object([("uri", Json::str("iron://ui/capture.png"))]),
    );
    for _ in 0..10 {
        if !out.is_empty() {
            break;
        }
        c.frame();
        out = c.take();
    }
    assert!(!out.is_empty(), "the capture read is answered");
    assert_ne!(error_code(&out[0]), Some(-32002), "{}", out[0].to_text());
    let config = config_with_rate_limit();
    let mut c = Client::with(config, AppHooks::default());
    let _ = c.request(
        Json::Number(1.0),
        "resources/read",
        Json::object([("uri", Json::str("iron://ui/theme"))]),
    );
    let out = c.request(
        Json::Number(2.0),
        "resources/read",
        Json::object([("uri", Json::str("iron://ui/theme"))]),
    );
    assert!(
        error_code(&out[0]).is_some_and(|code| code != -32002),
        "{}",
        out[0].to_text()
    );
}

fn config_with_rate_limit() -> McpConfig {
    config().with_rate_limit(Some(1))
}

// -------------------------------------------------------- cancellation ----

fn call_text(id: u64, tool: &str, args: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"{tool}","arguments":{args}}}}}"#
    )
}

/// M11: a wait the client no longer wants ends, and nothing is answered.
#[test]
fn notifications_cancelled_ends_a_wait_the_ui_thread_already_took() {
    let mut c = Client::new();
    // Never satisfied: nothing is named "Nothing".
    assert!(c
        .raw(&call_text(
            5,
            "wait_for",
            r#"{"label":"Nothing","max_frames":600}"#
        ))
        .is_empty());
    c.frame();
    assert_eq!(c.server.stats().pending, 1, "the wait is still going on");
    let out =
        c.raw(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":5}}"#);
    assert!(out.is_empty());
    assert_eq!(c.server.stats().pending, 0);
    assert!(!c.server.wants_frames());
    c.frame();
    assert!(c.take().is_empty(), "a cancelled request is not answered");
}

/// A2: a script the transport gave up on stops clicking.
#[test]
fn cancelling_a_script_by_its_ticket_stops_its_steps() {
    let mut c = Client::new();
    let script = call_text(
        9,
        "run_script",
        r#"{"steps":[{"tool":"wait_for","arguments":{"label":"Nothing","max_frames":50}},{"tool":"click","arguments":{"id":2}}]}"#,
    );
    assert!(c
        .raw_with(&script, &RequestHeaders::default(), 77)
        .is_empty());
    c.frame();
    c.frame();
    assert_eq!(c.server.stats().pending, 1);
    assert_eq!(c.server.cancel_ticket(&mut c.host, 77), 1);
    assert_eq!(c.server.stats().pending, 0);
    for _ in 0..5 {
        c.frame();
    }
    assert!(
        c.host.actions.is_empty(),
        "the script went on after the cancel"
    );
    assert!(c.take().is_empty());
    // A ticket nobody holds cancels nothing; 0 means "no ticket".
    assert_eq!(c.server.cancel_ticket(&mut c.host, 78), 0);
    assert_eq!(c.server.cancel_ticket(&mut c.host, 0), 0);
}

/// The confirmation of a request that timed out leaves the screen, and
/// approving it later does nothing.
#[test]
fn cancelling_a_request_withdraws_its_confirmation() {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let withdrawn = Rc::new(RefCell::new(Vec::new()));
    let (a, w) = (asked.clone(), withdrawn.clone());
    let hooks = AppHooks {
        on_confirmation: Some(Rc::new(move |id, _| a.borrow_mut().push(id))),
        on_confirmation_expired: Some(Rc::new(move |id| w.borrow_mut().push(id))),
        ..AppHooks::default()
    };
    let mut c = Client::with(config().with_confirmation(true), hooks);
    assert!(c
        .raw_with(
            &call_text(3, "click", r#"{"id":2}"#),
            &RequestHeaders::default(),
            5
        )
        .is_empty());
    assert_eq!(c.server.stats().confirmations.len(), 1);
    let cid = asked.borrow()[0];
    assert_eq!(c.server.cancel_ticket(&mut c.host, 5), 1);
    assert!(c.server.stats().confirmations.is_empty());
    assert_eq!(*withdrawn.borrow(), vec![cid]);
    // The user answers late: nothing runs.
    assert!(!c.server.resolve_confirmation(&mut c.host, cid, true));
    c.frame();
    assert!(c.host.actions.is_empty());
    assert!(c.take().is_empty());
}

#[test]
fn notifications_cancelled_withdraws_a_confirmation_too() {
    let withdrawn = Rc::new(Cell::new(0));
    let w = withdrawn.clone();
    let hooks = AppHooks {
        on_confirmation_expired: Some(Rc::new(move |_| w.set(w.get() + 1))),
        ..AppHooks::default()
    };
    let mut c = Client::with(config().with_confirmation(true), hooks);
    let _ = c.raw(&call_text(3, "click", r#"{"id":2}"#));
    assert_eq!(c.server.stats().confirmations.len(), 1);
    let _ =
        c.raw(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":3}}"#);
    assert!(c.server.stats().confirmations.is_empty());
    assert_eq!(withdrawn.get(), 1);
}

/// A cancel that names nothing known, or is malformed, is ignored.
#[test]
fn a_cancel_for_nothing_is_ignored() {
    let mut c = Client::new();
    for text in [
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":99}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled"}"#,
    ] {
        assert!(c.raw(text).is_empty(), "{text}");
    }
}
