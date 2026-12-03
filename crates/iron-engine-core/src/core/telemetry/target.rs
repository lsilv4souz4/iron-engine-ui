//! Widget target of a telemetry event, described without its value.

use super::*;
use crate::core::accessibility::AccessibleNode;
use crate::core::selector::{NameMatch, Segment, Selector};

/// The widget an event reached, as far as it can be described without its value.
#[derive(Debug, Clone, PartialEq)]
pub struct TelemetryTarget {
    /// Widget id of the hit or focused widget.
    pub id: u64,
    /// Short type name (`Md3Button`) of the widget that describes it.
    pub type_name: &'static str,
    /// Accessibility role of the nearest widget that exposes one.
    pub role: Option<AccessibilityRole>,
    /// Accessible name (the control's label), truncated. Never the value.
    pub label: Option<String>,
    /// Whether the widget was disabled.
    pub disabled: bool,
    /// Whether the widget accepts focus.
    pub focusable: bool,
    /// The test tag of the described widget (`@tag` in a selector), when it has one.
    pub tag: Option<String>,
    /// The selector path from the root to the described node, in the canonical
    /// form of [`Selector`] (`role=dialog name=Payment >> role=button name=Save`).
    /// A name cut by the label limit is left out, so the path still matches.
    pub path: Option<String>,
}
impl TelemetryTarget {
    /// Describes `id` inside `root`: the nearest widget on the path from `id`
    /// up to the root that exposes an accessibility node gives role, label and
    /// type; otherwise the widget itself gives its type only. Walks the tree
    /// once; call it for clicks, keys and hover changes, not per pointer move.
    pub fn resolve(
        root: &dyn Widget,
        id: WidgetId,
        boxes: &HashMap<WidgetId, LayoutRect>,
    ) -> Option<Self> {
        let mut path: Vec<&dyn Widget> = Vec::new();
        if !path_to(root, id, &mut path) {
            return None;
        }
        let deepest = path.last().copied()?;
        // The selector path is built from the same walk (one node per
        // ancestor), so it costs no extra pass over the tree.
        let segments: Vec<Segment> = path
            .iter()
            .filter_map(|widget| {
                let rect = boxes.get(&widget.id()).copied().unwrap_or_default();
                widget.accessible_node(rect).map(|node| node_segment(&node))
            })
            .collect();
        let described = path.iter().rev().find_map(|widget| {
            let rect = boxes.get(&widget.id()).copied().unwrap_or_default();
            widget.accessible_node(rect).map(|node| (*widget, node))
        });
        Some(match described {
            Some((widget, node)) => Self {
                id: id.0,
                type_name: short_type_name(widget.widget_type_name()),
                role: Some(node.role),
                // A text field's value never leaves the node: only its name.
                label: node.label.as_deref().map(truncate_label),
                disabled: node.is_disabled,
                focusable: node.is_focusable || widget.is_focusable(),
                tag: crate::core::test_tag::test_tag(widget.id()),
                path: (!segments.is_empty()).then(|| Selector::from_segments(segments).to_string()),
            },
            None => Self {
                id: id.0,
                type_name: short_type_name(deepest.widget_type_name()),
                role: None,
                label: None,
                disabled: false,
                focusable: deepest.is_focusable(),
                tag: None,
                path: None,
            },
        })
    }
    /// A control a person would expect to react to a click or a key.
    pub fn is_interactive(&self) -> bool {
        self.focusable || self.role.is_some_and(AccessibilityRole::is_activatable)
    }
}

fn path_to<'a>(widget: &'a dyn Widget, id: WidgetId, path: &mut Vec<&'a dyn Widget>) -> bool {
    path.push(widget);
    if widget.id() == id {
        return true;
    }
    let mut found = false;
    widget.visit_semantic_children(&mut |child| {
        if path_to(child, id, path) {
            found = true;
            std::ops::ControlFlow::Break(())
        } else {
            std::ops::ControlFlow::Continue(())
        }
    });
    if !found {
        path.pop();
    }
    found
}

/// The selector term that finds `node` again: its role and its name. A name
/// cut by the label limit is left out, because the cut text would not match.
fn node_segment(node: &AccessibleNode) -> Segment {
    let name = node
        .label
        .as_deref()
        .filter(|label| label.chars().count() <= LABEL_MAX_CHARS)
        .map(|label| NameMatch::Equals(label.to_owned()));
    Segment {
        roles: vec![node.role],
        name,
        states: Vec::new(),
        tag: None,
        nth: None,
    }
}

/// `iron_components::widgets::button::Md3Button<X>` → `Md3Button`.
pub(crate) fn short_type_name(full: &'static str) -> &'static str {
    let base = full.split('<').next().unwrap_or(full);
    base.rsplit("::").next().unwrap_or(base)
}

pub(super) fn truncate_label(label: &str) -> String {
    truncate(label, LABEL_MAX_CHARS)
}

pub(super) fn truncate(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}
