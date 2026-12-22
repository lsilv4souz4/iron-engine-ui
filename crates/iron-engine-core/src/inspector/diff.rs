//! Difference between two snapshots.

use std::collections::HashMap;

use super::snapshot::{NodeView, Snapshot};

/// Change in a node that exists in both snapshots.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// Node id.
    pub id: u64,
    /// Fields that changed, such as `"label"` or `"bounds"`.
    pub fields: Vec<&'static str>,
}

/// What was added, removed and changed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SnapshotDiff {
    /// Ids that exist only in the new snapshot, in its order.
    pub added: Vec<u64>,
    /// Ids that existed only in the old snapshot, in its order.
    pub removed: Vec<u64>,
    /// Nodes present in both with some differing field, in the new snapshot's order.
    pub changed: Vec<Change>,
}

impl SnapshotDiff {
    /// Whether the snapshots are equivalent.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }
}

fn changed_fields(a: &NodeView, b: &NodeView) -> Vec<&'static str> {
    let checks = [
        (a.parent != b.parent, "parent"),
        (a.role != b.role, "role"),
        (a.label != b.label, "label"),
        (a.origin != b.origin, "at"),
        (a.value != b.value, "value"),
        (a.bounds != b.bounds, "bounds"),
        (a.focusable != b.focusable, "focusable"),
        (a.focused != b.focused, "focused"),
        (a.disabled != b.disabled, "disabled"),
        (a.hidden != b.hidden, "hidden"),
        (a.offscreen != b.offscreen, "offscreen"),
        (a.range != b.range, "range"),
        (a.states != b.states, "states"),
    ];
    checks
        .into_iter()
        .filter(|(c, _)| *c)
        .map(|(_, n)| n)
        .collect()
}

/// Compares `before` with `after`.
pub fn diff(before: &Snapshot, after: &Snapshot) -> SnapshotDiff {
    let old: HashMap<u64, &NodeView> = before.nodes.iter().map(|n| (n.id, n)).collect();
    let new: HashMap<u64, &NodeView> = after.nodes.iter().map(|n| (n.id, n)).collect();
    let mut out = SnapshotDiff::default();
    for n in &after.nodes {
        match old.get(&n.id) {
            None => out.added.push(n.id),
            Some(o) => {
                let fields = changed_fields(o, n);
                if !fields.is_empty() {
                    out.changed.push(Change { id: n.id, fields });
                }
            }
        }
    }
    for n in &before.nodes {
        if !new.contains_key(&n.id) {
            out.removed.push(n.id);
        }
    }
    out
}
