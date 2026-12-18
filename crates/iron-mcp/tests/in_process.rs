//! An in-process MCP client drives the server against a fake host:
//! handshake, listing, deferred reads (one frame), tools by label, masking,
//! allowlist, confirmation, audit and zero idle work.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::security::{AuditKind, SecurityProfile};
use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibilityTree, AccessibleNode, SemanticAction,
};
use iron_engine_core::core::widget::WidgetId;
use iron_engine_core::layout::engine::LayoutRect;
use iron_mcp::json::Json;
use iron_mcp::server::McpCaptureError;
use iron_mcp::{AppHooks, McpConfig, McpError, McpHost, McpServer};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct FakeHost {
    actions: Vec<SemanticAction>,
    keys: Vec<(u32, bool)>,
    text: Vec<String>,
    frames_requested: usize,
    inert_requests: usize,
    focus_cleared: usize,
}

impl McpHost for FakeHost {
    fn dispatch_action(&mut self, action: &SemanticAction) -> bool {
        self.actions.push(action.clone());
        true
    }
    fn inject_key(&mut self, key_code: u32, ctrl: bool) -> bool {
        self.keys.push((key_code, ctrl));
        true
    }
    fn inject_text(&mut self, text: String) -> bool {
        self.text.push(text);
        true
    }
    fn request_frame(&mut self) {
        self.frames_requested += 1;
    }
    fn note_inert_request(&mut self) {
        self.inert_requests += 1;
    }
    fn clear_focus(&mut self) {
        self.focus_cleared += 1;
    }
    fn frame_counters(&self) -> Option<iron_engine_core::core::diagnostics::FrameCounters> {
        Some(iron_engine_core::core::diagnostics::FrameCounters::default())
    }
    fn theme_json(&self) -> Json {
        Json::object([("dark", Json::Bool(false))])
    }
    fn capture_rgba(&mut self) -> Result<(u32, u32, Vec<u8>), McpCaptureError> {
        Ok((2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255]))
    }
    fn telemetry_json(&self) -> Option<String> {
        Some("{\"frames\":3}".to_owned())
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
        AccessibleNode::new(WidgetId(3), AccessibilityRole::TextField, r)
            .with_label("Password")
            .with_value("hunter2")
            .with_password(true)
            .with_focusable(true),
        Some(WidgetId(1)),
    );
    t.insert_node(
        AccessibleNode::new(WidgetId(4), AccessibilityRole::TextField, r)
            .with_label("Name")
            .with_value("Ana")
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
    fn new(config: McpConfig, hooks: AppHooks) -> Self {
        Self {
            server: McpServer::new(config, hooks),
            host: FakeHost::default(),
            replies: Rc::default(),
            next: 1,
        }
    }
    fn send(&mut self, method: &str, params: Json) -> u64 {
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
        id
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
    fn call(&mut self, tool: &str, args: Json) -> Json {
        self.send(
            "tools/call",
            Json::object([("name", Json::str(tool)), ("arguments", args)]),
        );
        if self.replies.borrow().is_empty() {
            self.frame();
        }
        self.take().pop().unwrap_or(Json::Null)
    }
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

#[test]
fn profile_gates_the_server() {
    assert_eq!(
        McpConfig::from_profile(&SecurityProfile::default()).err(),
        Some(McpError::DisabledByProfile)
    );
    let config = McpConfig::from_profile(&allowed_profile());
    assert!(config.as_ref().is_ok_and(|c| c.token.len() == 32));
    // Default allowlist is read-only.
    assert!(config.is_ok_and(|c| c.is_allowed("read_value") && !c.is_allowed("click")));
}

#[test]
fn handshake_lists_and_deferred_tree() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?.with_all_tools();
    let audit = config.audit.clone();
    let mut c = Client::new(config, AppHooks::default());
    c.send(
        "initialize",
        Json::object([("protocolVersion", Json::str("2025-11-25"))]),
    );
    let init = c.take();
    assert_eq!(
        init[0]
            .get("result")
            .and_then(|r| r.get("protocolVersion"))
            .and_then(Json::as_str),
        Some("2025-11-25")
    );
    // Notification: no reply.
    let replies = c.replies.clone();
    c.server.handle_text(
        &mut c.host,
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}",
        Box::new(move |r| replies.borrow_mut().push(r)),
    );
    assert!(c.take().is_empty());
    c.send("tools/list", Json::Null);
    let tools = c.take();
    let count = tools[0]
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(Json::as_array)
        .map_or(0, <[Json]>::len);
    assert_eq!(count, iron_mcp::all_tools().count());
    // The tree waits for one frame; nothing is built before it.
    assert!(!c.server.wants_frames());
    c.send(
        "resources/read",
        Json::object([("uri", Json::str("iron://ui/accessibility-tree"))]),
    );
    assert!(c.take().is_empty());
    assert!(c.server.wants_frames());
    assert_eq!(c.host.frames_requested, 1);
    c.frame();
    let read = c.take();
    let text = read[0]
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(Json::as_array)
        .and_then(|a| a.first())
        .and_then(|a| a.get("text"))
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_owned();
    assert!(text.contains("Save"));
    assert!(!text.contains("hunter2"), "password leaked: {text}");
    assert!(text.contains(iron_mcp::server::MASK));
    // Zero idle work after the answer.
    assert!(!c.server.wants_frames());
    assert!(audit.entries().iter().any(|e| e.kind == AuditKind::McpCall));
    Ok(())
}

#[test]
fn tools_by_label_and_masking() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?.with_all_tools();
    let mut c = Client::new(config, AppHooks::default());
    let r = c.call("click", Json::object([("label", Json::str("save"))]));
    assert!(!is_error(&r), "{r:?}");
    assert_eq!(
        c.host.actions.last(),
        Some(&SemanticAction::Click(WidgetId(2)))
    );
    let r = c.call(
        "read_value",
        Json::object([("label", Json::str("Password"))]),
    );
    assert!(!result_text(&r).contains("hunter2"));
    let r = c.call("read_value", Json::object([("id", Json::Number(4.0))]));
    assert!(result_text(&r).contains("Ana"));
    let r = c.call(
        "type",
        Json::object([("label", Json::str("Name")), ("text", Json::str("Bia"))]),
    );
    assert!(!is_error(&r));
    assert_eq!(c.host.text.last().map(String::as_str), Some("Bia"));
    let r = c.call("press_keys", Json::object([("keys", Json::str("Ctrl+S"))]));
    assert!(!is_error(&r));
    assert_eq!(c.host.keys.last(), Some(&(83, true)));
    let r = c.call(
        "press_keys",
        Json::object([("keys", Json::str("Shift+Tab"))]),
    );
    // Shift and Alt are accepted; this host has no modifier
    // injection, so nothing took the key.
    assert!(!is_error(&r));
    assert!(result_text(&r).contains("nothing took it"));
    let r = c.call("click", Json::object([("label", Json::str("nothing"))]));
    assert!(is_error(&r));
    let r = c.call("wait_for_frame", Json::Null);
    assert!(result_text(&r).starts_with("frame "));
    Ok(())
}

#[test]
fn allowlist_and_confirmation_are_enforced_and_audited() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?;
    let audit = config.audit.clone();
    let mut c = Client::new(config, AppHooks::default());
    let r = c.call("click", Json::object([("id", Json::Number(2.0))]));
    assert!(is_error(&r));
    assert!(c.host.actions.is_empty());
    assert!(audit
        .entries()
        .iter()
        .any(|e| e.kind == AuditKind::McpCallDenied));

    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    let hooks = AppHooks {
        on_confirmation: Some(Rc::new(move |id, text: &str| {
            seen.borrow_mut().push((id, text.to_owned()))
        })),
        ..AppHooks::default()
    };
    let config = McpConfig::from_profile(&allowed_profile())?
        .with_all_tools()
        .with_confirmation(true);
    let mut c = Client::new(config, hooks);
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("click")),
            ("arguments", Json::object([("id", Json::Number(2.0))])),
        ]),
    );
    assert!(c.take().is_empty());
    let pending = asked.borrow().clone();
    assert_eq!(pending.len(), 1);
    assert_eq!(c.server.stats().confirmations.len(), 1);
    // Refused: error result, no action.
    assert!(c
        .server
        .resolve_confirmation(&mut c.host, pending[0].0, false));
    assert!(c.take().iter().all(is_error));
    assert!(c.host.actions.is_empty());
    // Allowed: runs after a frame.
    c.send(
        "tools/call",
        Json::object([
            ("name", Json::str("click")),
            ("arguments", Json::object([("id", Json::Number(2.0))])),
        ]),
    );
    let id = asked.borrow().last().map(|p| p.0).unwrap_or(0);
    assert!(c.server.resolve_confirmation(&mut c.host, id, true));
    c.frame();
    assert!(c.take().iter().all(|r| !is_error(r)));
    assert_eq!(c.host.actions.len(), 1);
    Ok(())
}

#[test]
fn hooks_resources_prompts_and_bad_input() -> Result<(), McpError> {
    let page = Rc::new(RefCell::new("home".to_owned()));
    let p = page.clone();
    let hooks = AppHooks {
        pages: vec![
            ("home".into(), "Início".into()),
            ("security".into(), "Segurança".into()),
        ],
        current_page: Some(Rc::new(move || p.borrow().clone())),
        navigate: Some(Rc::new({
            let page = page.clone();
            move |id: &str| {
                let ok = id == "home" || id == "security";
                if ok {
                    *page.borrow_mut() = id.to_owned();
                }
                ok
            }
        })),
        ..AppHooks::default()
    };
    let config = McpConfig::from_profile(&allowed_profile())?.with_all_tools();
    let mut c = Client::new(config, hooks);
    let r = c.call("navigate", Json::object([("page", Json::str("security"))]));
    assert!(!is_error(&r));
    assert_eq!(page.borrow().as_str(), "security");
    c.send(
        "resources/read",
        Json::object([("uri", Json::str("iron://ui/page"))]),
    );
    let text = c.take()[0].to_text();
    assert!(text.contains("security"));
    c.send(
        "resources/read",
        Json::object([("uri", Json::str("iron://ui/capture.png"))]),
    );
    // The capture waits for a frame, to read what the GPU drew.
    c.frame();
    let text = c.take()[0].to_text();
    assert!(text.contains("\"blob\":\"iVBORw0KGgo"), "{text}");
    c.send(
        "prompts/get",
        Json::object([
            ("name", Json::str("test_page")),
            ("arguments", Json::object([("page", Json::str("security"))])),
        ]),
    );
    assert!(c.take()[0].to_text().contains("Segurança"));
    c.send(
        "prompts/get",
        Json::object([
            ("name", Json::str("test_page")),
            ("arguments", Json::object([("page", Json::str("x"))])),
        ]),
    );
    assert!(c.take()[0].get("error").is_some());
    c.send("nope", Json::Null);
    assert!(c.take()[0].get("error").is_some());
    let replies = c.replies.clone();
    for bad in ["{", "[1]", "\"x\"", ""] {
        let replies = replies.clone();
        c.server.handle_text(
            &mut c.host,
            bad,
            Box::new(move |r| replies.borrow_mut().push(r)),
        );
    }
    assert!(c.take().iter().all(|r| r.get("error").is_some()));
    Ok(())
}

#[test]
fn capture_is_hidden_under_capture_protection() -> Result<(), McpError> {
    let profile = SecurityProfile {
        capture_protection: true,
        ..allowed_profile()
    };
    let config = McpConfig::from_profile(&profile)?.with_all_tools();
    let mut c = Client::new(config, AppHooks::default());
    c.send("resources/list", Json::Null);
    assert!(!c.take()[0].to_text().contains("capture.png"));
    c.send(
        "resources/read",
        Json::object([("uri", Json::str("iron://ui/capture.png"))]),
    );
    assert!(c.take()[0].get("error").is_some());
    Ok(())
}

#[test]
fn unknown_tool_suggests_a_near_miss_only() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?;
    let mut c = Client::new(config, AppHooks::default());
    let error_message = |reply: &Json| {
        reply
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let near = c.call("clik", Json::Null);
    assert_eq!(
        error_message(&near),
        "unknown tool clik; did you mean \"click\"?"
    );
    let far = c.call("zzzzzzzz", Json::Null);
    assert_eq!(error_message(&far), "unknown tool zzzzzzzz");
    Ok(())
}

#[test]
fn client_responses_are_not_answered() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?;
    let mut c = Client::new(config, AppHooks::default());
    let replies = c.replies.clone();
    c.server.handle_text(
        &mut c.host,
        r#"{"jsonrpc":"2.0","id":7,"result":{}}"#,
        Box::new(move |r| replies.borrow_mut().push(r)),
    );
    assert!(c.take().is_empty(), "a response must not get a reply");
    Ok(())
}

/// `navigate` with `state` opens the page and asks the app to
/// recreate it, from zero or with its session state; without `state` the
/// page is left as it is.
#[test]
fn navigate_recreates_the_page_when_asked() -> Result<(), McpError> {
    use iron_mcp::PageState;
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    let hooks = AppHooks {
        pages: vec![("inputs".into(), "Fields".into())],
        navigate: Some(Rc::new(|id: &str| id == "inputs")),
        recreate: Some(Rc::new(move |state: PageState| {
            seen.borrow_mut().push(state);
            true
        })),
        ..AppHooks::default()
    };
    let config = McpConfig::from_profile(&allowed_profile())?.with_all_tools();
    let mut c = Client::new(config, hooks);

    let open = |c: &mut Client, state: Option<&str>| {
        let mut args = vec![("page", Json::str("inputs"))];
        if let Some(state) = state {
            args.push(("state", Json::str(state)));
        }
        c.call("navigate", Json::object(args))
    };

    let r = open(&mut c, None);
    assert!(!is_error(&r));
    let r = open(&mut c, Some("keep"));
    assert!(!is_error(&r));
    assert!(
        asked.borrow().is_empty(),
        "the page is left as the session has it"
    );

    let r = open(&mut c, Some("fresh"));
    assert!(!is_error(&r), "{}", result_text(&r));
    assert!(result_text(&r).contains("fresh"));
    let r = open(&mut c, Some("session"));
    assert!(!is_error(&r), "{}", result_text(&r));
    assert_eq!(*asked.borrow(), [PageState::Fresh, PageState::Session]);

    let r = open(&mut c, Some("new"));
    assert!(is_error(&r));
    assert!(result_text(&r).contains("keep, fresh or session"));
    assert_eq!(
        asked.borrow().len(),
        2,
        "an unknown state recreates nothing"
    );
    Ok(())
}

/// An app without the hook answers that it cannot recreate, and
/// `fresh` empties the text cache so the page shapes its text again.
#[test]
fn navigate_fresh_needs_the_hook_and_empties_the_text_cache() -> Result<(), McpError> {
    use iron_engine_core::text::layout::TextLayout;
    let config = McpConfig::from_profile(&allowed_profile())?.with_all_tools();
    let bare = AppHooks {
        navigate: Some(Rc::new(|_: &str| true)),
        ..AppHooks::default()
    };
    let mut c = Client::new(config.clone(), bare);
    let r = c.call(
        "navigate",
        Json::object([("page", Json::str("a")), ("state", Json::str("fresh"))]),
    );
    assert!(is_error(&r));
    assert!(result_text(&r).contains("cannot recreate"));

    let hooks = AppHooks {
        navigate: Some(Rc::new(|_: &str| true)),
        recreate: Some(Rc::new(|_| true)),
        ..AppHooks::default()
    };
    let mut c = Client::new(config, hooks);
    let _ = TextLayout::measure_size("R47-22 text for the cache", 14);
    assert!(TextLayout::cache_stats().entries > 0);
    let r = c.call(
        "navigate",
        Json::object([("page", Json::str("a")), ("state", Json::str("session"))]),
    );
    assert!(!is_error(&r));
    assert!(
        TextLayout::cache_stats().entries > 0,
        "session keeps the caches"
    );
    let r = c.call(
        "navigate",
        Json::object([("page", Json::str("a")), ("state", Json::str("fresh"))]),
    );
    assert!(!is_error(&r));
    assert_eq!(TextLayout::cache_stats().entries, 0);
    Ok(())
}

/// `inspect_idle` is answered at once, by a request that asks the
/// host for no frame, so the interval it measures has none of its own.
#[test]
fn inspect_idle_is_answered_without_asking_for_a_frame() -> Result<(), McpError> {
    let config = McpConfig::from_profile(&allowed_profile())?.with_all_tools();
    let mut c = Client::new(config, AppHooks::default());
    let before = c.host.frames_requested;
    for action in ["start", "stop"] {
        c.send(
            "tools/call",
            Json::object([
                ("name", Json::str("inspect_idle")),
                ("arguments", Json::object([("action", Json::str(action))])),
            ]),
        );
        let replies = c.take();
        assert_eq!(replies.len(), 1, "{action} is answered before any frame");
        assert!(!is_error(&replies[0]), "{replies:?}");
    }
    assert_eq!(c.host.frames_requested, before, "no frame was asked for");
    assert_eq!(c.host.inert_requests, 2);
    Ok(())
}

/// An image stuck on its placeholder does no work, so the idle
/// counters cannot show it: `inspect_idle` names it from the `images` gauge.
#[test]
fn inspect_idle_names_images_still_on_their_placeholder() -> Result<(), McpError> {
    use iron_engine_core::image::{note_image_shown, ImageShown};
    let config = McpConfig::from_profile(&allowed_profile())?.with_all_tools();
    let mut c = Client::new(config, AppHooks::default());
    let idle = |c: &mut Client, action: &str| {
        c.call(
            "inspect_idle",
            Json::object([("action", Json::str(action))]),
        )
    };
    let _ = idle(&mut c, "start");
    note_image_shown(ImageShown::Nothing, ImageShown::Waiting);
    let r = idle(&mut c, "stop");
    note_image_shown(ImageShown::Waiting, ImageShown::Nothing);
    assert!(!is_error(&r), "{}", result_text(&r));
    assert!(
        result_text(&r).contains("images still on their placeholder: "),
        "{}",
        result_text(&r)
    );
    Ok(())
}

/// `navigate` with `state` gives up the focus before the rebuild,
/// hands named state its starting values and lets `caches` decide whether
/// the caches are emptied.
#[test]
fn navigate_recreates_with_given_values_and_cache_choice() -> Result<(), McpError> {
    use iron_engine_core::core::graph::{Owner, Signal};
    use iron_engine_core::text::layout::TextLayout;
    let hooks = AppHooks {
        navigate: Some(Rc::new(|_: &str| true)),
        recreate: Some(Rc::new(|_| true)),
        ..AppHooks::default()
    };
    let config = McpConfig::from_profile(&allowed_profile())?.with_all_tools();
    let mut c = Client::new(config, hooks);
    let open = |c: &mut Client, extra: Vec<(&'static str, Json)>| {
        let mut args = vec![("page", Json::str("a"))];
        args.extend(extra);
        c.call("navigate", Json::object(args))
    };

    // Session: the values go into the live state the app keeps.
    let owner = Owner::new();
    let (name, count) = owner.run(|| {
        (
            Signal::named("r47-23/name", String::new()),
            Signal::named("r47-23/count", 1.0_f64),
        )
    });
    let values = Json::object([
        ("r47-23/name", Json::str("Ana")),
        ("r47-23/count", Json::Number(7.0)),
        ("r47-23/later", Json::Bool(true)),
    ]);
    let r = open(
        &mut c,
        vec![("state", Json::str("session")), ("values", values)],
    );
    assert!(!is_error(&r), "{}", result_text(&r));
    assert!(
        result_text(&r).contains("3 value(s) given"),
        "{}",
        result_text(&r)
    );
    assert_eq!(name.get_untracked(), "Ana");
    assert_eq!(count.get_untracked(), 7.0);
    assert_eq!(
        c.host.focus_cleared, 1,
        "the focus is given up before the rebuild"
    );

    // Fresh: the page that is created next takes them.
    drop(owner);
    let r = open(
        &mut c,
        vec![
            ("state", Json::str("fresh")),
            ("values", Json::object([("r47-23/name", Json::str("Bia"))])),
        ],
    );
    assert!(!is_error(&r), "{}", result_text(&r));
    let owner = Owner::new();
    let fresh = owner.run(|| Signal::named("r47-23/name", String::new()));
    assert_eq!(fresh.get_untracked(), "Bia");
    let _ = iron_engine_core::core::graph::clear_pending_restore();

    // caches: fresh clears by default and keeps when told; session the reverse.
    let warm = || {
        let _ = TextLayout::measure_size("R47-23 cache", 14);
        assert!(TextLayout::cache_stats().entries > 0);
    };
    warm();
    let r = open(
        &mut c,
        vec![("state", Json::str("fresh")), ("caches", Json::str("keep"))],
    );
    assert!(
        result_text(&r).contains("caches kept"),
        "{}",
        result_text(&r)
    );
    assert!(TextLayout::cache_stats().entries > 0);
    let r = open(
        &mut c,
        vec![
            ("state", Json::str("session")),
            ("caches", Json::str("clear")),
        ],
    );
    assert!(
        result_text(&r).contains("caches cleared"),
        "{}",
        result_text(&r)
    );
    assert_eq!(TextLayout::cache_stats().entries, 0);

    let r = open(
        &mut c,
        vec![("state", Json::str("fresh")), ("caches", Json::str("x"))],
    );
    assert!(is_error(&r));
    let r = open(
        &mut c,
        vec![
            ("state", Json::str("fresh")),
            ("values", Json::object([("a", Json::Null)])),
        ],
    );
    assert!(is_error(&r));
    assert!(result_text(&r).contains("values.a"), "{}", result_text(&r));
    Ok(())
}
