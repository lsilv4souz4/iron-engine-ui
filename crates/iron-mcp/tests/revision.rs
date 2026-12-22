//! The revision of the UI's structure, `if_revision` and atomic scripts.
//!
//! Two clients look at one app. Each decides on the tree it read; a call
//! made for a structure that is no longer on screen is refused, nothing
//! done, with the current revision and what was mounted or unmounted.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::security::SecurityProfile;
use iron_engine_core::core::accessibility::SemanticAction;
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibilityTree, AccessibleNode};
use iron_engine_core::core::diagnostics::FrameCounters;
use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::widget::WidgetId;
use iron_engine_core::layout::engine::LayoutRect;
use iron_mcp::json::Json;
use iron_mcp::server::McpCaptureError;
use iron_mcp::{AppHooks, McpConfig, McpHost, McpServer, RequestHeaders};
use std::cell::RefCell;
use std::rc::Rc;

/// A host that counts the actions it was given and takes all but the
/// click on node 99.
#[derive(Default)]
struct FakeHost {
    clicks: Vec<u64>,
    on_click: Option<Box<dyn FnMut(u64)>>,
}

impl McpHost for FakeHost {
    fn dispatch_action(&mut self, action: &SemanticAction) -> bool {
        if let SemanticAction::Click(id) = action {
            if id.0 == 99 {
                return false;
            }
            self.clicks.push(id.0);
            if let Some(effect) = self.on_click.as_mut() {
                effect(id.0);
            }
        }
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
        None
    }
}

fn node(id: u64, role: AccessibilityRole, label: &str) -> AccessibleNode {
    AccessibleNode::new(
        WidgetId(id),
        role,
        LayoutRect::new(10.0 * id as f32, 10.0, 100.0, 48.0),
    )
    .with_label(label)
    .with_focusable(true)
}

/// A window (id 1) with the given nodes as its children.
fn tree(children: Vec<AccessibleNode>) -> AccessibilityTree {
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
    for child in children {
        t.insert_node(child, Some(WidgetId(1)));
    }
    t
}

/// The list screen: Save and Delete.
fn list() -> AccessibilityTree {
    tree(vec![
        node(2, AccessibilityRole::Button, "Save"),
        node(3, AccessibilityRole::Button, "Delete"),
    ])
}

/// The same structure with other words and places: a value typed, a label
/// that counts, a scroll.
fn list_later() -> AccessibilityTree {
    let mut save = node(2, AccessibilityRole::Button, "Save (2)").with_focused(true);
    save.bounds = LayoutRect::new(5.0, 80.0, 120.0, 48.0);
    tree(vec![save, node(3, AccessibilityRole::Button, "Delete")])
}

/// A confirmation opened over the list: Delete went away, a dialog came.
fn confirming() -> AccessibilityTree {
    let mut t = tree(vec![
        node(2, AccessibilityRole::Button, "Save"),
        node(7, AccessibilityRole::Dialog, "Delete 3 files?"),
    ]);
    t.insert_node(
        node(8, AccessibilityRole::Button, "Confirm"),
        Some(WidgetId(7)),
    );
    t
}

struct App {
    server: McpServer,
    host: FakeHost,
    replies: Rc<RefCell<Vec<String>>>,
    next: u64,
}

impl App {
    fn new() -> Self {
        let profile = SecurityProfile {
            mcp_allowed: true,
            ..SecurityProfile::default()
        };
        let config = McpConfig::from_profile(&profile)
            .expect("profile allows mcp")
            .with_all_tools()
            .with_confirmation(false);
        let mut app = Self {
            server: McpServer::new(config, AppHooks::default()),
            host: FakeHost::default(),
            replies: Rc::default(),
            next: 1,
        };
        app.send(
            1,
            "initialize",
            Json::object([("protocolVersion", Json::str("2025-06-18"))]),
        );
        app.replies.borrow_mut().clear();
        app
    }

    /// One request of the client on push channel `client`, as the HTTP
    /// transport gives the server a request with `Iron-Client`.
    fn send(&mut self, client: u64, method: &str, params: Json) {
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
        self.server.handle_text_with(
            &mut self.host,
            &text,
            &RequestHeaders {
                channel: client,
                ..RequestHeaders::default()
            },
            0,
            Box::new(move |r| replies.borrow_mut().push(r)),
        );
    }

    /// `client` calls `tool` with `tree` on screen; the answer's text and
    /// whether it is an error.
    fn call(
        &mut self,
        client: u64,
        tree: &AccessibilityTree,
        tool: &str,
        args: &str,
    ) -> (String, bool) {
        self.send(
            client,
            "tools/call",
            Json::object([
                ("name", Json::str(tool)),
                ("arguments", Json::parse(args).expect("arguments are JSON")),
            ]),
        );
        for _ in 0..8 {
            self.server.on_frame(tree);
            self.server.process_pending(&mut self.host);
            if !self.replies.borrow().is_empty() {
                break;
            }
        }
        let reply = self.replies.borrow_mut().pop().expect("the call answered");
        self.replies.borrow_mut().clear();
        let reply = Json::parse(&reply).unwrap_or(Json::Null);
        let result = reply.get("result");
        let text = result
            .and_then(|r| r.get("content"))
            .and_then(Json::as_array)
            .and_then(|c| c.first())
            .and_then(|c| c.get("text"))
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned();
        let error = matches!(
            result.and_then(|r| r.get("isError")),
            Some(Json::Bool(true))
        );
        (text, error)
    }

    /// The revision `inspect_tree` answers `client` with `tree` on screen.
    fn revision(&mut self, client: u64, tree: &AccessibilityTree) -> u64 {
        let (text, error) = self.call(client, tree, "inspect_tree", r#"{"format":"json"}"#);
        assert!(!error, "{text}");
        Json::parse(&text)
            .ok()
            .and_then(|json| json.get("revision").and_then(Json::as_u64))
            .unwrap_or_else(|| panic!("no revision in {text}"))
    }
}

const A: u64 = 1;
const B: u64 = 2;

#[test]
fn the_revision_names_the_structure_and_not_the_frame() {
    let mut app = App::new();
    let first = app.revision(A, &list());
    assert!(first >= 1);
    // Frames that mount nothing: words, places and focus changed.
    assert_eq!(app.revision(A, &list_later()), first);
    assert_eq!(app.revision(B, &list()), first);
    // A dialog mounted and a button went away.
    let second = app.revision(A, &confirming());
    assert_eq!(second, first + 1);
    assert_eq!(app.revision(B, &confirming()), second);
    // Back to the list: another change of structure.
    assert_eq!(app.revision(A, &list()), second + 1);

    // The text form ends with it; the node under a point and the
    // observability snapshot carry it too.
    let (text, _) = app.call(A, &list(), "inspect_tree", "{}");
    assert!(
        text.ends_with(&format!("revision {}\n", second + 1)),
        "{text}"
    );
    assert!(text.starts_with("Window #1"), "{text}");
    let (pick, error) = app.call(A, &list(), "inspect_pick", r#"{"x":30,"y":20}"#);
    assert!(
        !error && pick.ends_with(&format!("revision {}\n", second + 1)),
        "{pick}"
    );
    let (snapshot, _) = app.call(A, &list(), "observe_snapshot", "{}");
    let snapshot = Json::parse(&snapshot).expect("observe_snapshot is JSON");
    assert_eq!(
        snapshot.get("revision").and_then(Json::as_u64),
        Some(second + 1)
    );
    assert!(snapshot.get("observe").is_some());
}

#[test]
fn a_client_with_a_stale_revision_is_refused_and_told_what_changed() {
    let mut app = App::new();
    // Both read the list.
    let seen_by_a = app.revision(A, &list());
    let seen_by_b = app.revision(B, &list());
    assert_eq!(seen_by_a, seen_by_b);

    // A acts on what it read: accepted. The app answers by asking to confirm.
    let (text, error) = app.call(
        A,
        &list(),
        "click",
        &format!(r#"{{"id":3,"if_revision":{seen_by_a}}}"#),
    );
    assert!(!error, "{text}");
    assert_eq!(app.host.clicks, [3]);

    // B decided on the list and now clicks Save: the UI is another one.
    let (refusal, error) = app.call(
        B,
        &confirming(),
        "click",
        &format!(r#"{{"id":2,"if_revision":{seen_by_b}}}"#),
    );
    assert!(error, "{refusal}");
    assert_eq!(app.host.clicks, [3], "a refused call does nothing");
    let current = seen_by_b + 1;
    assert!(
        refusal.contains(&format!(
            "the call was made for revision {seen_by_b} and the UI is at revision {current}"
        )),
        "{refusal}"
    );
    // What was mounted and what went away, and nothing else.
    let changes: Vec<&str> = refusal
        .lines()
        .filter(|line| line.starts_with("+ ") || line.starts_with("- ") || line.starts_with("~ "))
        .collect();
    assert_eq!(
        changes,
        [
            "+ Dialog #7 \"Delete 3 files?\" (70, 10, 100×48)",
            "+ Button #8 \"Confirm\" (80, 10, 100×48)",
            "- Button #3 \"Delete\" (30, 10, 100×48)",
        ],
        "{refusal}"
    );

    // B reads again and acts on what is there now.
    assert_eq!(app.revision(B, &confirming()), current);
    let (text, error) = app.call(
        B,
        &confirming(),
        "click",
        &format!(r#"{{"id":8,"if_revision":{current}}}"#),
    );
    assert!(!error, "{text}");
    assert_eq!(app.host.clicks, [3, 8]);

    // Without if_revision a call is never refused for this.
    let (text, error) = app.call(A, &confirming(), "click", r#"{"id":2}"#);
    assert!(!error, "{text}");
    // A revision this run never gave, and a wrong type.
    let (text, error) = app.call(A, &confirming(), "click", r#"{"id":2,"if_revision":900}"#);
    assert!(error && text.contains("never gave revision 900"), "{text}");
    let (text, error) = app.call(A, &confirming(), "click", r#"{"id":2,"if_revision":"2"}"#);
    assert!(error && text.contains("if_revision"), "{text}");
    // A tool that only reads does not take it.
    let (text, error) = app.call(
        A,
        &confirming(),
        "read_value",
        r#"{"id":2,"if_revision":2}"#,
    );
    assert!(error && text.contains("if_revision"), "{text}");
    assert_eq!(app.host.clicks, [3, 8, 2]);
}

#[test]
fn a_script_is_tied_to_a_revision_as_a_whole_and_step_by_step() {
    let mut app = App::new();
    let seen = app.revision(A, &list());
    // The whole script: refused before its first step.
    let (text, error) = app.call(
        B,
        &confirming(),
        "run_script",
        &format!(r#"{{"if_revision":{seen},"steps":[{{"tool":"click","arguments":{{"id":2}}}}]}}"#),
    );
    assert!(error && text.starts_with("stale revision"), "{text}");
    assert!(app.host.clicks.is_empty());
    // One step: the ones before it ran, that one is the failure.
    let (text, error) = app.call(
        B,
        &confirming(),
        "run_script",
        &format!(
            r#"{{"steps":[{{"tool":"click","arguments":{{"id":2}}}},{{"tool":"click","arguments":{{"id":8,"if_revision":{seen}}}}}]}}"#
        ),
    );
    assert!(error, "{text}");
    let log = Json::parse(&text).expect("the script log is JSON");
    let steps = log.get("steps").and_then(Json::as_array).expect("steps");
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0].get("ok"), Some(&Json::Bool(true)));
    assert_eq!(steps[1].get("ok"), Some(&Json::Bool(false)));
    assert_eq!(app.host.clicks, [2]);
}

#[test]
fn an_atomic_script_that_fails_leaves_the_state_as_it_was() {
    let cart = Signal::named("revision_test.cart", 1_i64);
    let mut app = App::new();
    let adds = cart;
    app.host.on_click = Some(Box::new(move |_| adds.set(adds.get() + 10)));

    // Not atomic: the first step stays done when the second fails.
    let steps =
        r#""steps":[{"tool":"click","arguments":{"id":2}},{"tool":"click","arguments":{"id":99}}]"#;
    let (text, error) = app.call(
        A,
        &list_with_missing(),
        "run_script",
        &format!("{{{steps}}}"),
    );
    assert!(error, "{text}");
    assert_eq!(cart.get(), 11);
    assert!(!text.contains("rolled_back"), "{text}");

    // Atomic: the same script leaves the cart as it found it.
    let (text, error) = app.call(
        A,
        &list_with_missing(),
        "run_script",
        &format!(r#"{{"atomic":true,{steps}}}"#),
    );
    assert!(error, "{text}");
    assert_eq!(cart.get(), 11, "{text}");
    let log = Json::parse(&text).expect("the script log is JSON");
    assert_eq!(log.get("passed"), Some(&Json::Bool(false)));
    let restored = log
        .get("rolled_back")
        .and_then(|r| r.get("state"))
        .and_then(|s| s.get("restored"))
        .and_then(Json::as_u64);
    assert!(restored.is_some_and(|n| n >= 1), "{text}");

    // Atomic and every step passes: what the steps did stays.
    let (text, error) = app.call(
        A,
        &list(),
        "run_script",
        r#"{"atomic":true,"steps":[{"tool":"click","arguments":{"id":2}},{"tool":"click","arguments":{"id":3}}]}"#,
    );
    assert!(!error, "{text}");
    assert_eq!(cart.get(), 31);
    assert!(!text.contains("rolled_back"), "{text}");
}

/// The list plus a button the host refuses to click (id 99).
fn list_with_missing() -> AccessibilityTree {
    tree(vec![
        node(2, AccessibilityRole::Button, "Save"),
        node(3, AccessibilityRole::Button, "Delete"),
        node(99, AccessibilityRole::Button, "Broken"),
    ])
}

/// What a look at the revision costs on a large screen (printed, not
/// asserted): `cargo test --release -p iron-mcp --test revision cost -- --nocapture`.
#[test]
fn cost_of_a_look_at_the_revision() {
    let big = tree(
        (2..=2000u64)
            .map(|id| node(id, AccessibilityRole::Button, &format!("Item {id}")))
            .collect(),
    );
    let mut app = App::new();
    let with = iron_engine_core::time::Instant::now();
    for _ in 0..50 {
        let (text, error) = app.call(A, &big, "click", r#"{"id":2,"if_revision":1}"#);
        assert!(!error, "{text}");
    }
    let with = with.elapsed() / 50;
    let without = iron_engine_core::time::Instant::now();
    for _ in 0..50 {
        let (text, error) = app.call(A, &big, "click", r#"{"id":2}"#);
        assert!(!error, "{text}");
    }
    let without = without.elapsed() / 50;
    println!(
        "2000 nodes: click with if_revision {with:?}, without {without:?} per call (the call clones the tree either way)"
    );
}
