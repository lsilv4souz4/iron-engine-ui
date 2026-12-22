//! `inspect_tree` with `baseline` and `since`. A kept tree is
//! compared with the current one, node by node (matched by id): only the
//! lines added (+), removed (-) and changed (~) come back, in the text
//! format of `inspect_tree`.
//!
//! The first test pins the text and JSON output without those parameters
//! (the revision line included). To record again after an intended change:
//! `IRON_BLESS=1 cargo test -p iron-mcp --test inspect_tree_since`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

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
use iron_mcp::{AppHooks, McpConfig, McpHost, McpServer};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct FakeHost;

impl McpHost for FakeHost {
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
        None
    }
}

/// One node; its position follows its id, so the same id has the same bounds
/// in every tree this file builds.
fn node(id: u64, role: AccessibilityRole, label: &str, focused: bool) -> AccessibleNode {
    AccessibleNode::new(
        WidgetId(id),
        role,
        LayoutRect::new(10.0 * id as f32, 10.0, 100.0, 48.0),
    )
    .with_label(label)
    .with_focusable(true)
    .with_focused(focused)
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

/// Three children plus the window: 4 nodes.
fn screen_small() -> AccessibilityTree {
    let password = AccessibleNode::new(
        WidgetId(4),
        AccessibilityRole::TextField,
        LayoutRect::new(10.0, 100.0, 200.0, 48.0),
    )
    .with_label("Password")
    .with_value("hunter2")
    .with_password(true)
    .with_focusable(true);
    tree(vec![
        node(2, AccessibilityRole::Button, "Save", false),
        node(3, AccessibilityRole::Button, "Cancel", false),
        password,
    ])
}

/// The window plus 49 children, alternating buttons and texts: 50 nodes.
fn screen_50() -> AccessibilityTree {
    tree(
        (2..=50u64)
            .map(|id| {
                let role = if id % 2 == 0 {
                    AccessibilityRole::Button
                } else {
                    AccessibilityRole::StaticText
                };
                node(id, role, &format!("Item {id}"), false)
            })
            .collect(),
    )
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
            host: FakeHost,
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
    fn take(&mut self) -> Vec<Json> {
        self.replies
            .borrow_mut()
            .drain(..)
            .filter(|r| !r.is_empty())
            .map(|r| Json::parse(&r).unwrap_or(Json::Null))
            .collect()
    }
    /// Gives the server one frame of `tree`, sends one tools/call, returns its reply.
    fn call_on(&mut self, tree: &AccessibilityTree, tool: &str, args: Json) -> Json {
        self.send(
            "tools/call",
            Json::object([("name", Json::str(tool)), ("arguments", args)]),
        );
        self.server.on_frame(tree);
        self.server.process_pending(&mut self.host);
        self.take().pop().unwrap_or(Json::Null)
    }
}

fn initialized() -> Client {
    let profile = SecurityProfile {
        mcp_allowed: true,
        ..SecurityProfile::default()
    };
    let mut c = Client::new(McpConfig::from_profile(&profile).expect("profile allows mcp"));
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

fn is_tool_error(reply: &Json) -> bool {
    matches!(
        reply.get("result").and_then(|r| r.get("isError")),
        Some(Json::Bool(true))
    )
}

/// The lines of the tree or of its changes. The last line of every answer
/// names the revision of the structure (`revision N`); it is left out here.
fn lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|line| !line.starts_with("revision "))
        .collect()
}

/// Keeps `before` as "last", then asks for the change against it with `after`.
fn change_since_last(before: &AccessibilityTree, after: &AccessibilityTree) -> String {
    let mut c = initialized();
    c.call_on(
        before,
        "inspect_tree",
        Json::object([("baseline", Json::str("last"))]),
    );
    let reply = c.call_on(
        after,
        "inspect_tree",
        Json::object([
            ("since", Json::str("last")),
            ("baseline", Json::str("last")),
        ]),
    );
    result_text(&reply)
}

/// Recorded before the change: text and JSON, with no new parameter.
fn recorded() -> String {
    let mut out = String::new();
    let mut c = initialized();
    for (label, tree) in [("screen_small", screen_small()), ("screen_50", screen_50())] {
        for (format, args) in [
            ("text", Json::Null),
            ("json", Json::object([("format", Json::str("json"))])),
        ] {
            let reply = c.call_on(&tree, "inspect_tree", args);
            out.push_str(&format!("== {label} {format}\n"));
            out.push_str(&result_text(&reply));
            out.push('\n');
        }
    }
    out
}

#[test]
fn inspect_tree_without_since_or_baseline_is_byte_for_byte_unchanged() {
    let now = recorded();
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("IRON_BLESS").is_some() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/inspect_tree_since.golden"
        );
        std::fs::write(path, &now).unwrap();
        return;
    }
    let golden = include_str!("inspect_tree_since.golden");
    assert!(golden.lines().count() > 40, "the golden file is empty");
    assert!(!now.contains("hunter2"), "password leaked: {now}");
    for (i, (a, b)) in now.lines().zip(golden.lines()).enumerate() {
        assert_eq!(a, b, "line {} differs", i + 1);
    }
    assert_eq!(now.lines().count(), golden.lines().count());
}

#[test]
fn since_reports_an_added_node_only() {
    let before = tree(vec![node(2, AccessibilityRole::Button, "Save", false)]);
    let after = tree(vec![
        node(2, AccessibilityRole::Button, "Save", false),
        node(5, AccessibilityRole::Button, "New", false),
    ]);
    let out = change_since_last(&before, &after);
    let l = lines(&out);
    assert_eq!(l.len(), 1, "{out}");
    assert!(
        l.first().is_some_and(|x| x.starts_with("+ ")
            && x.contains("Button #5")
            && x.contains("\"New\"")),
        "{out}"
    );
}

#[test]
fn since_reports_a_removed_node_only() {
    let before = tree(vec![
        node(2, AccessibilityRole::Button, "Save", false),
        node(3, AccessibilityRole::Button, "Cancel", false),
    ]);
    let after = tree(vec![node(2, AccessibilityRole::Button, "Save", false)]);
    let out = change_since_last(&before, &after);
    let l = lines(&out);
    assert_eq!(l.len(), 1, "{out}");
    assert!(
        l.first().is_some_and(|x| x.starts_with("- ")
            && x.contains("Button #3")
            && x.contains("\"Cancel\"")),
        "{out}"
    );
}

#[test]
fn since_reports_a_node_whose_label_changed() {
    let before = tree(vec![node(2, AccessibilityRole::Button, "Save", false)]);
    let after = tree(vec![node(2, AccessibilityRole::Button, "Save now", false)]);
    let out = change_since_last(&before, &after);
    let l = lines(&out);
    assert_eq!(l.len(), 1, "{out}");
    assert!(
        l.first().is_some_and(|x| x.starts_with("~ ")
            && x.contains("Button #2")
            && x.contains("\"Save now\"")),
        "{out}"
    );
}

#[test]
fn since_reports_a_node_whose_state_changed() {
    let before = tree(vec![node(2, AccessibilityRole::Button, "Save", false)]);
    let after = tree(vec![node(2, AccessibilityRole::Button, "Save", true)]);
    let out = change_since_last(&before, &after);
    let l = lines(&out);
    assert_eq!(l.len(), 1, "{out}");
    assert!(
        l.first().is_some_and(|x| x.starts_with("~ ")
            && x.contains("Button #2")
            && x.contains("[focused]")),
        "{out}"
    );
}

#[test]
fn since_with_nothing_changed_says_so_in_one_line() {
    let out = change_since_last(&screen_small(), &screen_small());
    let l = lines(&out);
    assert_eq!(l.len(), 1, "{out}");
    assert!(
        l.first()
            .is_some_and(|x| x.starts_with("nothing changed since baseline \"last\"")),
        "{out}"
    );
}

#[test]
fn since_without_a_kept_tree_gives_the_whole_tree_and_a_warning_first() {
    let mut c = initialized();
    let whole = result_text(&c.call_on(&screen_small(), "inspect_tree", Json::Null));
    let out = result_text(&c.call_on(
        &screen_small(),
        "inspect_tree",
        Json::object([("since", Json::str("nope"))]),
    ));
    let first = out.lines().next().unwrap_or_default();
    assert!(
        first.contains("no baseline named \"nope\""),
        "first line: {first}"
    );
    let rest: String = out.split_inclusive('\n').skip(1).collect();
    assert_eq!(rest, whole, "{out}");
}

#[test]
fn since_with_format_json_is_a_tool_error_that_says_what_to_do() {
    let mut c = initialized();
    let reply = c.call_on(
        &screen_small(),
        "inspect_tree",
        Json::object([("since", Json::str("last")), ("format", Json::str("json"))]),
    );
    assert!(is_tool_error(&reply), "{reply:?}");
    let text = result_text(&reply);
    assert!(text.contains("format \"text\""), "{text}");
}

#[test]
fn ninth_baseline_name_is_refused_and_reused_names_are_free() {
    let mut c = initialized();
    let tree = screen_small();
    for i in 0..8 {
        let reply = c.call_on(
            &tree,
            "inspect_tree",
            Json::object([("baseline", Json::str(format!("b{i}")))]),
        );
        assert!(!is_tool_error(&reply), "name b{i}: {reply:?}");
    }
    let refused = c.call_on(
        &tree,
        "inspect_tree",
        Json::object([("baseline", Json::str("b8"))]),
    );
    assert!(is_tool_error(&refused), "{refused:?}");
    assert!(
        result_text(&refused).contains("8 tree baselines"),
        "{refused:?}"
    );
    let reused = c.call_on(
        &tree,
        "inspect_tree",
        Json::object([("baseline", Json::str("b3"))]),
    );
    assert!(!is_tool_error(&reused), "{reused:?}");
}

/// Informative: the bytes of a one-node change against the whole tree, in a
/// tree of 50 nodes. Prints the numbers; asserts only that
/// the change is smaller than the whole tree.
#[test]
fn informative_bytes_of_one_change_against_the_whole_tree_in_50_nodes() {
    let before = screen_50();
    let after = tree(
        (2..=50u64)
            .map(|id| {
                let role = if id % 2 == 0 {
                    AccessibilityRole::Button
                } else {
                    AccessibilityRole::StaticText
                };
                let label = if id == 25 {
                    "Item 25 mudado".to_owned()
                } else {
                    format!("Item {id}")
                };
                node(id, role, &label, false)
            })
            .collect(),
    );
    let mut c = initialized();
    let whole = result_text(&c.call_on(&after, "inspect_tree", Json::Null));
    c.call_on(
        &before,
        "inspect_tree",
        Json::object([("baseline", Json::str("last"))]),
    );
    let diff = result_text(&c.call_on(
        &after,
        "inspect_tree",
        Json::object([
            ("since", Json::str("last")),
            ("baseline", Json::str("last")),
        ]),
    ));
    println!(
        "B.5 bytes: whole tree (text, 50 nodes) = {} B; one changed node as diff = {} B; diff = {:.1}% of the whole tree",
        whole.len(),
        diff.len(),
        100.0 * diff.len() as f64 / whole.len() as f64
    );
    println!("example diff:\n{diff}");
    assert!(
        diff.len() < whole.len(),
        "diff {} >= whole {}",
        diff.len(),
        whole.len()
    );
    assert_eq!(lines(&diff).len(), 1, "{diff}");
}
