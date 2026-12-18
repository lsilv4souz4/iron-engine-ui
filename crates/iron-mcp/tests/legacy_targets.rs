//! The old target fields (`id`, `tag`, `label`, `label_exact`, `role`,
//! `count`) must keep giving the same answers once they go through the
//! selector adapter. The answers recorded in `legacy_targets.golden` were
//! taken from the code that did not use the selector; this test replays every
//! combination and compares text and error flag line by line.
//!
//! To record again after an intended change: `IRON_BLESS=1 cargo test -p iron-mcp --test legacy_targets`.

#![allow(clippy::unwrap_used)]

#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::security::SecurityProfile;
use iron_engine_core::core::accessibility::SemanticAction;
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibilityTree, AccessibleNode};
use iron_engine_core::core::widget::WidgetId;
use iron_engine_core::layout::engine::LayoutRect;
use iron_mcp::json::Json;
use iron_mcp::server::McpCaptureError;
use iron_mcp::{AppHooks, McpConfig, McpHost, McpServer};
use std::cell::RefCell;
use std::rc::Rc;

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
}

fn node(id: u64, role: AccessibilityRole, label: Option<&str>) -> AccessibleNode {
    let node = AccessibleNode::new(
        WidgetId(id),
        role,
        LayoutRect::new(0.0, id as f32 * 10.0, 100.0, 20.0),
    );
    match label {
        Some(label) => node.with_label(label),
        None => node,
    }
}

/// Repeated labels, mixed roles, accents, an empty label, a disabled twin and
/// a node outside the root (an overlay) that comes last in tree order.
fn tree() -> AccessibilityTree {
    use AccessibilityRole as R;
    let mut t = AccessibilityTree::new();
    t.insert_node(node(1, R::Window, Some("App")), None);
    let rows = [
        (2, R::Button, Some("Salvar"), true, false),
        (3, R::Button, Some("Salvar"), true, true),
        (4, R::Button, Some("Salvar como"), true, false),
        (5, R::TextField, Some("Nome"), true, false),
        (6, R::TextField, Some("nome"), true, false),
        (7, R::Tab, Some("Ação"), true, false),
        (8, R::Tab, Some("AÇÃO"), true, false),
        (9, R::StaticText, Some("9"), false, false),
        (10, R::StaticText, Some("Exporting 9%"), false, false),
        (11, R::ListItem, Some("Item"), false, false),
        (12, R::ListItem, Some("Item"), false, false),
        (13, R::ListItem, Some("Item"), false, false),
        (14, R::Button, None, true, false),
        (15, R::Button, Some(""), true, false),
        (16, R::Button, Some("  Salvar "), true, false),
    ];
    for (id, role, label, focusable, disabled) in rows {
        t.insert_node(
            node(id, role, label)
                .with_focusable(focusable)
                .with_disabled(disabled),
            Some(WidgetId(1)),
        );
    }
    // Outside the root: an overlay no parent lists.
    t.insert_node(
        node(99, R::Button, Some("Salvar")).with_focusable(true),
        Some(WidgetId(98)),
    );
    t
}

struct Client {
    server: McpServer,
    host: FakeHost,
    replies: Rc<RefCell<Vec<String>>>,
    next: u64,
}

impl Client {
    fn new() -> Self {
        let profile = SecurityProfile {
            mcp_allowed: true,
            ..SecurityProfile::default()
        };
        let config = McpConfig::development(&profile)
            .unwrap()
            .with_rate_limit(None);
        let mut c = Self {
            server: McpServer::new(config, AppHooks::default()),
            host: FakeHost,
            replies: Rc::default(),
            next: 1,
        };
        c.send(
            "initialize",
            Json::object([("protocolVersion", Json::str("2025-03-26"))]),
        );
        c.replies.borrow_mut().clear();
        c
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
    /// One call and its answer as `ok|error: text`.
    fn call(&mut self, tool: &str, args: Json) -> String {
        self.send(
            "tools/call",
            Json::object([("name", Json::str(tool)), ("arguments", args)]),
        );
        self.server.on_frame(&tree());
        self.server.process_pending(&mut self.host);
        let reply = self
            .replies
            .borrow_mut()
            .drain(..)
            .filter(|r| !r.is_empty())
            .map(|r| Json::parse(&r).unwrap_or(Json::Null))
            .next_back()
            .unwrap_or(Json::Null);
        let result = reply.get("result");
        let text = result
            .and_then(|r| r.get("content"))
            .and_then(Json::as_array)
            .and_then(|c| c.first())
            .and_then(|c| c.get("text"))
            .and_then(Json::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| reply.to_text());
        let error = result
            .and_then(|r| r.get("isError"))
            .and_then(Json::as_bool)
            .unwrap_or(true);
        format!("{}: {}", if error { "error" } else { "ok" }, text)
    }
}

fn args(
    role: Option<&str>,
    label: Option<&str>,
    exact: Option<bool>,
    count: Option<u64>,
    state: Option<&str>,
) -> Json {
    let mut fields: Vec<(&str, Json)> = Vec::new();
    if let Some(role) = role {
        fields.push(("role", Json::str(role)));
    }
    if let Some(label) = label {
        fields.push(("label", Json::str(label)));
    }
    if let Some(exact) = exact {
        fields.push(("label_exact", Json::Bool(exact)));
    }
    if let Some(count) = count {
        fields.push(("count", Json::Number(count as f64)));
    }
    if let Some(state) = state {
        fields.push(("state", Json::str(state)));
    }
    Json::object(fields)
}

fn recorded() -> String {
    let mut c = Client::new();
    let roles = [
        None,
        Some("button"),
        Some("Button"),
        Some("textfield"),
        Some("TextField"),
        Some("tab"),
        Some("listitem"),
        Some("nonexistent"),
    ];
    let labels = [
        None,
        Some("Salvar"),
        Some("salvar"),
        Some("  SALVAR "),
        Some("Salv"),
        Some(""),
        Some("Ação"),
        Some("acao"),
        Some("9"),
        Some("Item"),
        Some("xyz"),
    ];
    let mut out = String::new();
    for role in roles {
        for label in labels {
            for exact in [None, Some(false), Some(true)] {
                let key = format!("role={role:?} label={label:?} exact={exact:?}");
                if label.is_some() || role.is_some() {
                    for count in [None, Some(0), Some(1), Some(2), Some(3)] {
                        let answer = c.call("assert", args(role, label, exact, count, None));
                        out.push_str(&format!("assert {key} count={count:?} => {answer}\n"));
                    }
                    let absent = c.call("assert", args(role, label, exact, None, Some("absent")));
                    out.push_str(&format!("assert {key} absent => {absent}\n"));
                }
                if let Some(label) = label {
                    let answer = c.call("read_value", args(role, Some(label), exact, None, None));
                    out.push_str(&format!("read_value {key} => {answer}\n"));
                }
            }
        }
    }
    // The label-only path of `select`, and the id and tag paths.
    for label in labels.into_iter().flatten() {
        let answer = c.call("select", Json::object([("label", Json::str(label))]));
        out.push_str(&format!("select label={label:?} => {answer}\n"));
    }
    for id in [1u64, 2, 99, 1000] {
        let answer = c.call(
            "read_value",
            Json::object([("id", Json::Number(id as f64))]),
        );
        out.push_str(&format!("read_value id={id} => {answer}\n"));
    }
    let answer = c.call("read_value", Json::object([("tag", Json::str("nope"))]));
    out.push_str(&format!("read_value tag=nope => {answer}\n"));
    let answer = c.call("read_value", Json::Null);
    out.push_str(&format!("read_value nothing => {answer}\n"));
    out
}

#[test]
fn old_target_fields_give_the_recorded_answers() {
    let now = recorded();
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("IRON_BLESS").is_some() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/legacy_targets.golden");
        std::fs::write(path, &now).unwrap();
        return;
    }
    let golden = include_str!("legacy_targets.golden");
    assert!(golden.lines().count() > 500, "the golden file is empty");
    for (i, (a, b)) in now.lines().zip(golden.lines()).enumerate() {
        assert_eq!(a, b, "line {} differs", i + 1);
    }
    assert_eq!(now.lines().count(), golden.lines().count());
}

// ---------------------------------------------------------------- `selector`

fn selector(text: &str) -> Json {
    Json::object([("selector", Json::str(text))])
}

#[test]
fn selector_finds_one_node_and_matches_the_older_fields() {
    let mut c = Client::new();
    let by_selector = c.call("read_value", selector("role=button name==Salvar nth=1"));
    assert!(by_selector.starts_with("ok: "), "{by_selector}");
    assert!(by_selector.contains("\"id\":2"), "{by_selector}");
    // Same node as the older fields named, once the label is no longer repeated.
    let older = c.call(
        "read_value",
        args(Some("button"), Some("Salvar como"), Some(true), None, None),
    );
    let new = c.call("read_value", selector("role=button name==\"Salvar como\""));
    assert_eq!(older, new);
    // Tools that name a node all take it.
    let focused = c.call("focus", selector("role=textfield name=NOME nth=1"));
    assert!(focused.starts_with("ok: "), "{focused}");
}

#[test]
fn selector_counts_and_absent_work_in_assert() {
    let mut c = Client::new();
    let count = |c: &mut Client, text: &str, n: u64| {
        let mut fields = vec![("selector", Json::str(text))];
        fields.push(("count", Json::Number(n as f64)));
        c.call("assert", Json::object(fields))
    };
    // 3 Salvar buttons, one of them outside the root.
    assert!(count(&mut c, "role=button name==Salvar", 3).starts_with("ok: "));
    let wrong = count(&mut c, "role=button name==Salvar", 2);
    assert!(wrong.contains("3 node(s) matching selector"), "{wrong}");
    let absent = c.call(
        "assert",
        Json::object([
            ("selector", Json::str("role=tab name==Nada")),
            ("state", Json::str("absent")),
        ]),
    );
    assert_eq!(absent, "ok: absent");
}

#[test]
fn selector_errors_say_what_to_do_next() {
    let mut c = Client::new();
    // Parse error: position, what was expected, an example.
    let parse = c.call("read_value", selector("role=buton"));
    println!("{parse}");
    assert!(
        parse.starts_with("error: selector error at byte 5"),
        "{parse}"
    );
    assert!(parse.contains("did you mean `button`"), "{parse}");
    assert!(
        parse.contains("valid example: role=button name=Save"),
        "{parse}"
    );
    // A parse error is not "absent".
    let absent = c.call(
        "assert",
        Json::object([
            ("selector", Json::str("nth=0")),
            ("state", Json::str("absent")),
        ]),
    );
    println!("{absent}");
    assert!(
        absent.starts_with("error: selector error at byte"),
        "{absent}"
    );
    // Nothing matched.
    let none = c.call("read_value", selector("role=tab name==Nada"));
    println!("{none}");
    assert!(
        none.contains("no node matched selector \"role=tab name==Nada\""),
        "{none}"
    );
    assert!(none.contains("name~="), "{none}");
    // More than one: count, advice, one line per candidate, at most five.
    let many = c.call("read_value", selector("role=button"));
    println!("{many}");
    assert!(many.contains("7 nodes matched selector"), "{many}");
    assert!(many.contains("nth=1") && many.contains("nth=-1"), "{many}");
    assert_eq!(
        many.lines().filter(|l| l.starts_with('#')).count(),
        5,
        "{many}"
    );
    assert!(many.contains("and 2 more"), "{many}");
    assert!(many.contains("#2 button \"Salvar\""), "{many}");
    // Mixing the two ways is refused and names the field.
    let mixed = c.call(
        "read_value",
        Json::object([
            ("selector", Json::str("role=button")),
            ("label", Json::str("Salvar")),
        ]),
    );
    println!("{mixed}");
    assert!(
        mixed.starts_with("error: give either selector or the older fields"),
        "{mixed}"
    );
    assert!(mixed.contains("selector and label"), "{mixed}");
    let wrong_type = c.call(
        "read_value",
        Json::object([("selector", Json::Number(3.0))]),
    );
    assert!(
        wrong_type.contains("selector must be a string"),
        "{wrong_type}"
    );
}

#[test]
fn the_tool_schema_describes_selector() {
    let mut c = Client::new();
    c.send("tools/list", Json::Null);
    let reply = c
        .replies
        .borrow_mut()
        .drain(..)
        .next_back()
        .unwrap_or_default();
    let tools = Json::parse(&reply).unwrap_or(Json::Null);
    let click = tools
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(Json::as_array)
        .and_then(|t| {
            t.iter()
                .find(|t| t.get("name").and_then(Json::as_str) == Some("click"))
        })
        .and_then(|t| t.get("inputSchema"))
        .and_then(|s| s.get("properties"))
        .and_then(|p| p.get("selector"))
        .and_then(|s| s.get("description"))
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_owned();
    assert!(click.contains("role=button name=Save"), "{click}");
    assert!(
        click.contains("role=dialog >> role=button name=OK"),
        "{click}"
    );
    assert!(click.contains("nth=3"), "{click}");
}
