//! Where a widget was made, as `inspect_tree` shows it: the line of the app
//! for a widget it built, the app line of the widget above for a part built
//! inside a component, and `created_in` to keep only one file's widgets.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use iron_components::security::SecurityProfile;
use iron_engine_core::core::accessibility::SemanticAction;
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibilityTree, AccessibleNode};
use iron_engine_core::core::diagnostics::FrameCounters;
use iron_engine_core::core::widget::WidgetId;
use iron_engine_core::inspector::{is_app_file, Snapshot};
use iron_engine_core::layout::engine::LayoutRect;
use iron_mcp::json::Json;
use iron_mcp::server::McpCaptureError;
use iron_mcp::{AppHooks, McpConfig, McpHost, McpServer};
use std::cell::RefCell;
use std::rc::Rc;

/// A host that has the tree of the last call on screen.
#[derive(Default)]
struct FakeHost {
    tree: Option<AccessibilityTree>,
}

impl McpHost for FakeHost {
    fn main_tree(&self) -> Option<AccessibilityTree> {
        self.tree.clone()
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
        None
    }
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
        self.host.tree = Some(tree.clone());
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

/// A window with a list made here (an app line) and a row id made by Rust's
/// own library (through a function value), the way a component makes the
/// ids of its rows: the row is a part of the list.
fn screen() -> (AccessibilityTree, u32) {
    let list = WidgetId::next();
    let list_line = line!() - 1;
    let row = std::iter::repeat_with(WidgetId::next)
        .next()
        .expect("an id");
    let mut t = AccessibilityTree::new();
    let rect = LayoutRect::new(0.0, 0.0, 100.0, 48.0);
    t.insert_node(
        AccessibleNode::new(WidgetId(1), AccessibilityRole::Window, rect),
        None,
    );
    t.insert_node(
        AccessibleNode::new(list, AccessibilityRole::List, rect).with_label("Folders"),
        Some(WidgetId(1)),
    );
    t.insert_node(
        AccessibleNode::new(row, AccessibilityRole::ListItem, rect).with_label("Inbox"),
        Some(list),
    );
    (t, list_line)
}

#[test]
fn engine_and_rust_lines_are_not_app_lines() {
    assert!(is_app_file(
        "examples/iron-gallery/src/demos/navigation/sample.rs"
    ));
    assert!(is_app_file("src/main.rs"));
    assert!(is_app_file("crates/iron-mcp/tests/widget_origins.rs"));
    assert!(!is_app_file("crates/iron-controls/src/list.rs"));
    assert!(!is_app_file("crates\\iron-components\\src\\tabs.rs"));
    assert!(!is_app_file(
        "C:/Users/a/.cargo/registry/src/index/iron-controls-0.6.0/src/list.rs"
    ));
    assert!(!is_app_file("/rustc/abc/library/core/src/ops/function.rs"));
    assert!(!is_app_file(
        "C:/Users/a/.rustup/toolchains/stable/lib/rustlib/src/rust/library/core/src/ops/function.rs"
    ));
    assert!(
        is_app_file("crates/iron-controls-extra/src/x.rs"),
        "another crate"
    );
}

#[test]
fn a_part_shows_the_line_of_the_widget_that_holds_it() {
    let (tree, list_line) = screen();
    let snapshot = Snapshot::capture(&tree);
    let list = snapshot
        .nodes
        .iter()
        .find(|n| n.role == "List")
        .expect("list");
    let row = snapshot
        .nodes
        .iter()
        .find(|n| n.role == "ListItem")
        .expect("row");
    let here = format!("iron-mcp/tests/widget_origins.rs:{list_line}");
    assert!(list.origin_in_app);
    assert!(
        list.origin.as_deref().is_some_and(|o| o.ends_with(&here)),
        "{:?}",
        list.origin
    );
    assert_eq!(list.built_in, None);
    assert!(!row.origin_in_app, "{:?}", row.origin);
    assert!(
        row.built_in.as_deref().is_some_and(|o| o.ends_with(&here)),
        "{:?}",
        row.built_in
    );
    let text = snapshot.to_text();
    assert!(
        text.contains(&format!("\"Folders\" (0, 0, 100×48) at crates/{here}")),
        "{text}"
    );
    assert!(
        text.contains(&format!("\"Inbox\" (0, 0, 100×48) in crates/{here}")),
        "{text}"
    );
    let json = snapshot.to_json();
    assert!(
        json.contains(&format!("\"in\":\"crates/{here}\"")),
        "{json}"
    );
}

#[test]
fn created_in_keeps_one_file_with_its_ancestors() {
    let (tree, _) = screen();
    let mut c = initialized();
    // The nodes of an answer: its last line names the revision.
    let nodes = |text: &str| text.lines().filter(|l| !l.starts_with("revision ")).count();
    let all = result_text(&c.call_on(&tree, "inspect_tree", Json::object::<&str>([])));
    assert_eq!(nodes(&all), 3, "{all}");
    let mine = result_text(&c.call_on(
        &tree,
        "inspect_tree",
        Json::object([("created_in", Json::str("widget_origins.rs"))]),
    ));
    assert_eq!(nodes(&mine), 3, "the window stays as an ancestor: {mine}");
    let none = c.call_on(
        &tree,
        "inspect_tree",
        Json::object([("created_in", Json::str("no_such_file.rs"))]),
    );
    assert!(is_tool_error(&none));
    assert!(
        result_text(&none).contains("no widget on screen"),
        "{}",
        result_text(&none)
    );
}

/// A switch bound to a named signal: tracing the switch by its widget id
/// finds the effect its constructor made, and the signal behind it.
#[test]
fn a_widget_is_traced_to_the_signal_it_shows() {
    use iron_engine_core::core::graph::{Owner, Signal};
    use iron_engine_core::core::prop::Prop;
    use iron_engine_core::core::widget::Widget;
    let owner = Owner::new();
    let switch = owner.run(|| {
        let dark = Signal::named("dark_mode", false);
        iron_components::widgets::Md3Switch::new(Prop::Signal(dark))
    });
    let rect = LayoutRect::new(0.0, 0.0, 52.0, 32.0);
    let mut tree = AccessibilityTree::new();
    tree.insert_node(
        AccessibleNode::new(WidgetId(1), AccessibilityRole::Window, rect),
        None,
    );
    tree.insert_node(
        switch
            .accessibility_node(rect)
            .expect("a switch has a node"),
        Some(WidgetId(1)),
    );
    let mut c = initialized();
    let reply = c.call_on(
        &tree,
        "inspect_reactive",
        Json::object([
            ("view", Json::str("trace")),
            ("widget", Json::String(switch.id().0.to_string())),
        ]),
    );
    let text = result_text(&reply);
    assert!(!is_tool_error(&reply), "{text}");
    assert!(
        text.contains("dark_mode"),
        "the signal behind the switch: {text}"
    );
    assert!(
        text.contains(&format!("\"id\":\"{}\"", switch.id().0)),
        "the effect names its widget by its id, as text: {text}"
    );
    drop(switch);
    drop(owner);
}

/// The catalog as a resource: the index, then one component in full.
#[test]
fn the_catalog_is_read_as_a_resource() {
    let mut c = initialized();
    c.send("resources/list", Json::object::<&str>([]));
    let list = c.take().pop().unwrap_or(Json::Null).to_text();
    assert!(list.contains("iron://ui/catalog"), "{list}");
    let read = |c: &mut Client, uri: &str| {
        c.send("resources/read", Json::object([("uri", Json::str(uri))]));
        c.take().pop().unwrap_or(Json::Null)
    };
    let index = read(&mut c, "iron://ui/catalog");
    let text = index
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(Json::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("text"))
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_owned();
    assert!(
        text.contains("\"Md3Switch\""),
        "{}",
        &text[..text.len().min(300)]
    );
    let one = read(&mut c, "iron://ui/catalog/Md3Switch").to_text();
    assert!(
        one.contains("with_on_change"),
        "{}",
        &one[..one.len().min(300)]
    );
    let none = read(&mut c, "iron://ui/catalog/NoSuchWidget").to_text();
    assert!(none.contains("no component named NoSuchWidget"), "{none}");
}
