//! The accessibility tree as JSON, in reading order.
//! Split out of `server.rs`; every public item keeps its
//! `iron_mcp::server` path.

use super::*;

/// Node ids in tree order (root first, depth-first).
pub(super) fn tree_order(tree: &AccessibilityTree) -> Vec<WidgetId> {
    let mut out = Vec::new();
    let mut stack: Vec<WidgetId> = tree.root.as_ref().map(|r| vec![r.id]).unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        out.push(id);
        if let Some(children) = tree.children.get(&id) {
            stack.extend(children.iter().rev());
        }
    }
    // Nodes not reachable from the root (detached overlays) come last.
    let mut rest: Vec<_> = tree
        .nodes
        .keys()
        .filter(|id| !seen.contains(id))
        .copied()
        .collect();
    rest.sort_by_key(|id| id.0);
    out.extend(rest);
    out
}

/// `role:label/role:label` from the root: stable across runs while the UI
/// structure is the same (ids are stable only within a run).
pub(super) fn node_path(
    tree: &AccessibilityTree,
    parents: &HashMap<WidgetId, WidgetId>,
    id: WidgetId,
) -> String {
    let mut parts = Vec::new();
    let mut current = Some(id);
    let mut guard = 0;
    while let Some(node_id) = current {
        guard += 1;
        if guard > 256 {
            break;
        }
        if let Some(node) = tree.nodes.get(&node_id) {
            let label = node.label.clone().unwrap_or_default();
            let label: String = label.chars().take(40).collect();
            parts.push(format!("{}:{label}", node.role.short()));
        }
        current = parents.get(&node_id).copied();
    }
    parts.reverse();
    parts.join("/")
}

pub(super) fn node_json(node: &AccessibleNode, path: &str) -> Json {
    let mut map: Vec<(&str, Json)> = vec![
        ("id", Json::Number(node.id.0 as f64)),
        ("path", Json::str(path)),
        ("role", Json::str(node.role.short())),
        (
            "bounds",
            Json::Array(
                node.bounds
                    .to_array()
                    .iter()
                    .map(|v| Json::Number(f64::from(*v)))
                    .collect(),
            ),
        ),
    ];
    if let Some(tag) = iron_engine_core::core::test_tag::test_tag(node.id) {
        map.push(("tag", Json::String(tag)));
    }
    if let Some(label) = &node.label {
        map.push(("label", Json::str(label.clone())));
    }
    // Passwords never leave the app, not even their length.
    let value = if node.is_password {
        Some(MASK.to_owned())
    } else {
        node.value.clone()
    };
    if let Some(value) = value {
        map.push(("value", Json::String(value)));
    }
    // What a screen reader reads after the name (an app's warning on
    // a timeline clip, say); a test can check it too.
    if let Some(description) = &node.description {
        map.push(("description", Json::str(description.clone())));
    }
    if node.is_password {
        map.push(("password", Json::Bool(true)));
    }
    if node.is_focusable {
        map.push(("focusable", Json::Bool(true)));
    }
    if node.is_focused {
        map.push(("focused", Json::Bool(true)));
    }
    if node.is_disabled {
        map.push(("disabled", Json::Bool(true)));
    }
    if let Some(selected) = node.selected {
        map.push(("selected", Json::Bool(selected)));
    }
    if let Some(expanded) = node.expanded {
        map.push(("expanded", Json::Bool(expanded)));
    }
    if let Some(toggled) = node.toggled {
        map.push((
            "toggled",
            Json::str(match toggled {
                AccessibleToggled::True => "true",
                AccessibleToggled::False => "false",
                AccessibleToggled::Mixed => "mixed",
            }),
        ));
    }
    if let Some(range) = node.range {
        // An unbounded side has no `min`/`max` (an infinite number
        // is not JSON).
        let mut fields = vec![("value", Json::Number(range.value))];
        if let Some(min) = range.min_bound() {
            fields.push(("min", Json::Number(min)));
        }
        if let Some(max) = range.max_bound() {
            fields.push(("max", Json::Number(max)));
        }
        map.push(("range", Json::object(fields)));
    }
    if let Some(scroll) = node.scroll {
        map.push((
            "scroll",
            Json::object([
                ("x", Json::Number(f64::from(scroll.x))),
                ("x_max", Json::Number(f64::from(scroll.x_max))),
                ("y", Json::Number(f64::from(scroll.y))),
                ("y_max", Json::Number(f64::from(scroll.y_max))),
            ]),
        ));
    }
    Json::object(map)
}

/// The whole tree as `{nodes:[...]}` in tree order with parent ids.
pub fn tree_json(tree: &AccessibilityTree) -> Json {
    let mut parents = HashMap::new();
    for (parent, children) in &tree.children {
        for child in children {
            parents.insert(*child, *parent);
        }
    }
    let nodes = tree_order(tree)
        .into_iter()
        .filter_map(|id| tree.nodes.get(&id))
        .map(|node| {
            let mut json = node_json(node, &node_path(tree, &parents, node.id));
            if let (Json::Object(map), Some(parent)) = (&mut json, parents.get(&node.id)) {
                map.insert("parent".to_owned(), Json::Number(parent.0 as f64));
            }
            json
        })
        .collect();
    Json::object([("nodes", Json::Array(nodes))])
}

/// The text line of one node, as `inspect_tree` prints it, without indentation.
pub(super) fn single_node_text(
    snapshot: &iron_engine_core::inspector::Snapshot,
    id: u64,
) -> String {
    let one = iron_engine_core::inspector::Snapshot {
        nodes: snapshot
            .find(id)
            .map(|n| {
                let mut n = n.clone();
                n.depth = 0;
                vec![n]
            })
            .unwrap_or_default(),
    };
    one.to_text()
}
