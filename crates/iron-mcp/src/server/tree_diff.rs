//! `inspect_tree` with `since`. The current tree is compared with a
//! tree the client kept (`baseline`), node by node, matched by node id. Only
//! the changed nodes come back, as lines of the `inspect_tree` text format,
//! each one prefixed by `+` (added), `-` (removed) or `~` (changed).

use iron_engine_core::inspector::{NodeView, Snapshot};
use std::collections::{HashMap, HashSet};

/// Most trees a server keeps at once (one per `baseline` name).
pub(super) const MAX_BASELINES: usize = 8;

/// The changes from `old` to `new`, one text line each (every line ends with
/// a newline). Added and changed nodes come first, in the order of `new`;
/// removed nodes come last, in the order of `old`. A changed line shows the
/// node as it is now. Empty when nothing changed.
///
/// A node counts as changed when any field of its view differs: role, label,
/// value, bounds, state, depth or parent.
pub(super) fn changes(old: &Snapshot, new: &Snapshot) -> String {
    let before: HashMap<u64, &NodeView> = old.nodes.iter().map(|n| (n.id, n)).collect();
    let after: HashSet<u64> = new.nodes.iter().map(|n| n.id).collect();
    let mut out = String::new();
    for node in &new.nodes {
        match before.get(&node.id) {
            None => push_line(&mut out, '+', node),
            Some(prev) if **prev != *node => push_line(&mut out, '~', node),
            Some(_) => {}
        }
    }
    for node in &old.nodes {
        if !after.contains(&node.id) {
            push_line(&mut out, '-', node);
        }
    }
    out
}

/// The changes of structure from `old` to `new`, one text line each: nodes
/// mounted (`+`), unmounted (`-`) and nodes with another parent or role
/// (`~`). What a frame changes without mounting anything (label, value,
/// bounds, state) is not a change here.
pub(super) fn structure_changes(old: &Snapshot, new: &Snapshot) -> Vec<String> {
    let before: HashMap<u64, &NodeView> = old.nodes.iter().map(|n| (n.id, n)).collect();
    let after: HashSet<u64> = new.nodes.iter().map(|n| n.id).collect();
    let mut lines = Vec::new();
    let mut line = |sign: char, node: &NodeView| {
        let mut text = String::new();
        push_line(&mut text, sign, node);
        // The depth of a node says nothing next to lines of other parents.
        lines.push(format!(
            "{sign} {}",
            text.get(2..).unwrap_or_default().trim_start()
        ));
    };
    for node in &new.nodes {
        match before.get(&node.id) {
            None => line('+', node),
            Some(prev) if prev.parent != node.parent || prev.role != node.role => line('~', node),
            Some(_) => {}
        }
    }
    for node in &old.nodes {
        if !after.contains(&node.id) {
            line('-', node);
        }
    }
    lines
}

/// One node as the text format prints it, with its sign in front.
fn push_line(out: &mut String, sign: char, node: &NodeView) {
    let one = Snapshot {
        nodes: vec![node.clone()],
    };
    out.push(sign);
    out.push(' ');
    out.push_str(&one.to_text());
}
