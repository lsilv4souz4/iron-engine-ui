//! Snapshot of the accessibility tree.

use std::collections::HashSet;

use crate::core::accessibility::{AccessibilityTree, AccessibleNode, AccessibleToggled};
use crate::core::WidgetId;

use super::json;

/// Rectangle in logical pixels (dp).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl Rect {
    /// Whether the point is inside (left and top edges inclusive).
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }

    /// Whether `other` is entirely inside this rectangle, with half a pixel of slack.
    pub fn encloses(&self, other: &Rect) -> bool {
        const SLACK: f32 = 0.5;
        other.x + SLACK >= self.x
            && other.y + SLACK >= self.y
            && other.x + other.width <= self.x + self.width + SLACK
            && other.y + other.height <= self.y + self.height + SLACK
    }
}

/// A node as the inspector shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeView {
    /// Widget id.
    pub id: u64,
    /// Parent id, if any.
    pub parent: Option<u64>,
    /// Depth from the root (root = 0).
    pub depth: usize,
    /// Semantic role, by variant name.
    pub role: String,
    /// Announced label.
    pub label: Option<String>,
    /// Current value. Passwords appear masked.
    pub value: Option<String>,
    /// Rectangle in the layout.
    pub bounds: Rect,
    /// Can receive focus.
    pub focusable: bool,
    /// Has focus.
    pub focused: bool,
    /// Is disabled.
    pub disabled: bool,
    /// Outside the exposed tree (`aria-hidden`).
    pub hidden: bool,
    /// Mounted but scrolled out of the area that shows it; `bounds`
    /// is its real place.
    pub offscreen: bool,
    /// No path to the root.
    pub orphan: bool,
    /// Activatable (button, link, menu item...).
    pub activatable: bool,
    /// Numeric range: (value, minimum, maximum).
    pub range: Option<(f64, f64, f64)>,
    /// Position (1-based) and size of the set.
    pub set_position: (Option<usize>, Option<usize>),
    /// Hierarchical level.
    pub level: Option<usize>,
    /// The states the node declares: `selected` or `unselected`, `checked`,
    /// `unchecked` or `mixed`, `expanded` or `collapsed`, `invalid`, and `busy`
    /// (content on its way: a deferred block that is loading). Empty
    /// for a node that has none of them.
    pub states: Vec<&'static str>,
    /// Where the widget was created (`file:line`, see
    /// [`WidgetId::origin`]): with the `inspector` feature and a widget built
    /// by a constructor; `None` otherwise.
    pub origin: Option<String>,
    /// For a part built inside a component (a list row, a tab, a cell): the
    /// line of the app that created the nearest widget above it, when its own
    /// [`origin`](Self::origin) is a line of the engine or of Rust itself.
    pub built_in: Option<String>,
    /// Whether [`origin`](Self::origin) is a line of the app.
    pub origin_in_app: bool,
}

/// The states of a node, by the names the checks of the automation use.
fn states(node: &AccessibleNode) -> Vec<&'static str> {
    let either = |state: Option<bool>, yes, no| state.map(|on| if on { yes } else { no });
    [
        either(node.selected, "selected", "unselected"),
        node.toggled.map(|toggled| match toggled {
            AccessibleToggled::True => "checked",
            AccessibleToggled::False => "unchecked",
            AccessibleToggled::Mixed => "mixed",
        }),
        either(node.expanded, "expanded", "collapsed"),
        node.is_invalid.then_some("invalid"),
        node.busy.then_some("busy"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Text that replaces the value of a password field.
pub(crate) const PASSWORD_MASK: &str = "••••";

impl NodeView {
    fn from_node(node: &AccessibleNode, parent: Option<u64>, depth: usize, orphan: bool) -> Self {
        let value = if node.is_password {
            node.value.as_ref().map(|_| PASSWORD_MASK.to_string())
        } else {
            node.value.clone()
        };
        Self {
            id: node.id.0,
            parent,
            depth,
            role: node.role.short().to_owned(),
            label: node.label.clone(),
            value,
            bounds: Rect {
                x: node.bounds.x,
                y: node.bounds.y,
                width: node.bounds.width,
                height: node.bounds.height,
            },
            focusable: node.is_focusable,
            focused: node.is_focused,
            disabled: node.is_disabled,
            hidden: node.hidden,
            offscreen: node.offscreen,
            orphan,
            activatable: node.activates(),
            range: node.range.map(|r| (r.value, r.min, r.max)),
            set_position: (node.pos_in_set, node.set_size),
            level: node.level,
            states: states(node),
            origin: node.id.origin().map(super::place),
            built_in: None,
            origin_in_app: node
                .id
                .origin()
                .is_some_and(|at| super::is_app_file(at.file())),
        }
    }
}

/// Snapshot of the tree: nodes in depth-first traversal order, orphans at the end.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    /// Nodes in traversal order.
    pub nodes: Vec<NodeView>,
}

impl Snapshot {
    /// Takes the snapshot. Never alters the tree; cycles are cut.
    pub fn capture(tree: &AccessibilityTree) -> Self {
        let mut nodes = Vec::with_capacity(tree.nodes.len());
        let mut seen: HashSet<WidgetId> = HashSet::with_capacity(tree.nodes.len());
        if let Some(root) = &tree.root {
            let mut stack: Vec<(WidgetId, Option<u64>, usize)> = vec![(root.id, None, 0)];
            while let Some((id, parent, depth)) = stack.pop() {
                if !seen.insert(id) {
                    continue;
                }
                let Some(node) = tree.nodes.get(&id) else {
                    continue;
                };
                nodes.push(NodeView::from_node(node, parent, depth, false));
                if let Some(children) = tree.children.get(&id) {
                    for child in children.iter().rev() {
                        stack.push((*child, Some(id.0), depth + 1));
                    }
                }
            }
        }
        let mut orphans: Vec<&AccessibleNode> = tree
            .nodes
            .values()
            .filter(|n| !seen.contains(&n.id))
            .collect();
        orphans.sort_by_key(|n| n.id.0);
        for node in orphans {
            nodes.push(NodeView::from_node(node, None, 0, true));
        }
        // A part takes the app line of the nearest widget above it; parents
        // come before their children, so one pass in order is enough.
        let mut app_line: std::collections::HashMap<u64, String> =
            std::collections::HashMap::with_capacity(nodes.len());
        for node in &mut nodes {
            let above = node.parent.and_then(|p| app_line.get(&p).cloned());
            let own = node.origin.clone().filter(|_| node.origin_in_app);
            if own.is_none() {
                node.built_in = above.clone();
            }
            if let Some(line) = own.or(above) {
                app_line.insert(node.id, line);
            }
        }
        Self { nodes }
    }

    /// Only the nodes created in a file whose path contains `file` (as
    /// [`NodeView::origin`] gives it), with their ancestors so each keeps its
    /// place in the tree. The order and depths stay those of the whole tree.
    pub fn created_in(&self, file: &str) -> Self {
        let mut keep: HashSet<u64> = HashSet::new();
        for node in &self.nodes {
            let here = node
                .origin
                .iter()
                .chain(node.built_in.iter())
                .filter_map(|o| o.rsplit_once(':'))
                .any(|(path, _)| path.contains(file));
            if here {
                let mut at = Some(node);
                while let Some(n) = at {
                    if !keep.insert(n.id) {
                        break;
                    }
                    at = n.parent.and_then(|p| self.find(p));
                }
            }
        }
        Self {
            nodes: self
                .nodes
                .iter()
                .filter(|n| keep.contains(&n.id))
                .cloned()
                .collect(),
        }
    }

    /// Node by id.
    pub fn find(&self, id: u64) -> Option<&NodeView> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Deepest visible node under the point; on a tie, the last in traversal.
    pub fn pick(&self, x: f32, y: f32) -> Option<&NodeView> {
        let mut best: Option<&NodeView> = None;
        for node in self.nodes.iter().filter(|n| !n.orphan && !n.hidden) {
            if node.bounds.contains(x, y) && best.is_none_or(|b| node.depth >= b.depth) {
                best = Some(node);
            }
        }
        best
    }

    /// Path from the root to the node, like a DevTools breadcrumb.
    pub fn path(&self, id: u64) -> Vec<&NodeView> {
        let mut path = Vec::new();
        let mut current = self.find(id);
        while let Some(node) = current {
            if path.len() > self.nodes.len() {
                break;
            }
            path.push(node);
            current = node.parent.and_then(|p| self.find(p));
        }
        path.reverse();
        path
    }

    /// Indented tree, one line per node.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for n in &self.nodes {
            out.push_str(&"  ".repeat(n.depth));
            if n.orphan {
                out.push_str("[orphan] ");
            }
            out.push_str(&format!("{} #{}", n.role, n.id));
            if let Some(label) = &n.label {
                out.push_str(&format!(" \"{label}\""));
            }
            if let Some(value) = &n.value {
                out.push_str(&format!(" = {value}"));
            }
            let b = n.bounds;
            out.push_str(&format!(" ({}, {}, {}×{})", b.x, b.y, b.width, b.height));
            match (&n.origin, &n.built_in) {
                (Some(origin), _) if n.origin_in_app => out.push_str(&format!(" at {origin}")),
                (_, Some(built_in)) => out.push_str(&format!(" in {built_in}")),
                (Some(origin), None) => out.push_str(&format!(" at {origin}")),
                (None, None) => {}
            }
            for (flag, name) in [
                (n.focused, "focused"),
                (n.disabled, "disabled"),
                (n.hidden, "hidden"),
                (n.offscreen, "offscreen"),
            ] {
                if flag {
                    out.push_str(&format!(" [{name}]"));
                }
            }
            // "Not selected" on every option of a list says nothing new.
            for state in &n.states {
                if !matches!(*state, "unselected" | "unchecked") {
                    out.push_str(&format!(" [{state}]"));
                }
            }
            out.push('\n');
        }
        out
    }

    /// JSON in the format `{"nodes":[{...}]}`. `states` is there only in the
    /// nodes that have some.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"nodes\":[");
        for (i, n) in self.nodes.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!("{{\"id\":{},\"parent\":", n.id));
            match n.parent {
                Some(p) => out.push_str(&p.to_string()),
                None => out.push_str("null"),
            }
            out.push_str(&format!(",\"depth\":{},\"role\":", n.depth));
            json::string(&mut out, &n.role);
            out.push_str(",\"label\":");
            json::opt_string(&mut out, n.label.as_deref());
            out.push_str(",\"value\":");
            json::opt_string(&mut out, n.value.as_deref());
            out.push_str(",\"bounds\":[");
            let b = n.bounds;
            for (j, v) in [b.x, b.y, b.width, b.height].into_iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                json::number(&mut out, v);
            }
            out.push_str(&format!(
                "],\"focusable\":{},\"focused\":{},\"disabled\":{},\"hidden\":{},\"offscreen\":{},\"orphan\":{}",
                n.focusable, n.focused, n.disabled, n.hidden, n.offscreen, n.orphan
            ));
            if !n.states.is_empty() {
                out.push_str(&format!(",\"states\":[\"{}\"]", n.states.join("\",\"")));
            }
            if let Some(origin) = &n.origin {
                out.push_str(",\"at\":");
                json::string(&mut out, origin);
            }
            if let Some(built_in) = &n.built_in {
                out.push_str(",\"in\":");
                json::string(&mut out, built_in);
            }
            out.push('}');
        }
        out.push_str("]}");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::accessibility::{AccessibilityRole, AccessibleNode};
    use crate::inspector::diff;

    fn option(selected: bool) -> Snapshot {
        let node = AccessibleNode::new(
            WidgetId(7),
            AccessibilityRole::RadioButton,
            Default::default(),
        )
        .with_label("125")
        .with_selected(selected);
        Snapshot {
            nodes: vec![NodeView::from_node(&node, None, 0, false)],
        }
    }

    /// Choosing an option that already has the focus changes nothing but its
    /// state: the tree has to tell it, or whoever compares two trees sees
    /// no effect.
    #[test]
    fn choosing_an_option_changes_the_tree() {
        let (before, after) = (option(false), option(true));
        assert_ne!(before.to_json(), after.to_json());
        assert!(after.to_json().contains("\"states\":[\"selected\"]}"));
        assert!(after.to_text().contains("[selected]"));
        assert!(!before.to_text().contains("selected"));
        assert_eq!(diff(&before, &after).changed[0].fields, ["states"]);
    }

    /// A node with no state keeps the JSON it had.
    #[test]
    fn a_node_without_states_says_nothing_of_them() {
        let node = AccessibleNode::new(
            WidgetId(1),
            AccessibilityRole::StaticText,
            Default::default(),
        );
        let view = NodeView::from_node(&node, None, 0, false);
        assert!(!Snapshot { nodes: vec![view] }.to_json().contains("states"));
    }
}
