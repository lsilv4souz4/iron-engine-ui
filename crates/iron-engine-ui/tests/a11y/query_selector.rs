//! `A11yQuery` matches labels with the selector's comparison, and takes
//! selector text through `A11yQuery::select`. `by_role` and `by_label` keep their
//! answers (order of id, exact label with case).

#![allow(clippy::unwrap_used)]

use crate::support::A11yQuery;
use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibilityTree, AccessibleNode};
use iron_engine_ui::core::widget::WidgetId;
use iron_engine_ui::layout::LayoutRect;

fn node(id: u64, role: AccessibilityRole, label: Option<&str>) -> AccessibleNode {
    let node = AccessibleNode::new(WidgetId(id), role, LayoutRect::new(0.0, 0.0, 10.0, 10.0));
    match label {
        Some(label) => node.with_label(label),
        None => node,
    }
}

fn query() -> A11yQuery {
    let mut tree = AccessibilityTree::new();
    tree.insert_node(node(1, AccessibilityRole::Window, Some("App")), None);
    // Ids out of tree order, to tell the order of id from the order of the tree.
    for (id, role, label) in [
        (7, AccessibilityRole::Button, Some("Save")),
        (3, AccessibilityRole::Button, Some("save")),
        (5, AccessibilityRole::Button, None),
        (4, AccessibilityRole::Button, Some("")),
        (6, AccessibilityRole::TextField, Some("Name")),
    ] {
        tree.insert_node(node(id, role, label), Some(WidgetId(1)));
    }
    A11yQuery::from_tree(tree)
}

fn ids(nodes: &[&AccessibleNode]) -> Vec<u64> {
    nodes.iter().map(|n| n.id.0).collect()
}

#[test]
fn by_label_stays_exact_and_case_sensitive() {
    let q = query();
    assert_eq!(q.by_label("Save").map(|n| n.id.0), Some(7));
    assert_eq!(q.by_label("save").map(|n| n.id.0), Some(3));
    assert!(q.by_label("SAVE").is_none());
    assert!(q.by_label("Sav").is_none());
    // The empty label is a label; a node with no label is not found by it.
    assert_eq!(q.by_label("").map(|n| n.id.0), Some(4));
}

#[test]
fn by_role_keeps_the_order_of_id() {
    let q = query();
    assert_eq!(ids(&q.by_role(AccessibilityRole::Button)), [3, 4, 5, 7]);
}

#[test]
fn select_takes_selector_text_in_tree_order() {
    let q = query();
    assert_eq!(ids(&q.select("role=button").unwrap()), [7, 3, 5, 4]);
    assert_eq!(ids(&q.select("role=button name=SAVE").unwrap()), [7, 3]);
    assert_eq!(ids(&q.select("role=button name==Save").unwrap()), [7]);
    assert_eq!(
        ids(&q.select("role=window >> role=textfield").unwrap()),
        [6]
    );
    assert_eq!(ids(&q.select("role=button nth=-1").unwrap()), [4]);
}

#[test]
fn select_reports_a_text_that_does_not_parse() {
    let q = query();
    let error = q.select("role=buton").unwrap_err();
    assert_eq!(error.position, 5);
    assert!(
        error.to_string().contains("did you mean `button`"),
        "{error}"
    );
}
