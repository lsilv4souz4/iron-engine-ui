//! The revision of the UI's structure.
//!
//! A number that names the structure a client saw: which nodes exist, the
//! role of each and its parent. It rises when a look at the tree finds
//! another structure (a screen opened, a dialog closed, a row mounted) and
//! stays through what a frame changes without mounting anything (a value
//! typed, a position, the focus). `inspect_tree`, `inspect_pick` and
//! `observe_snapshot` give it; a tool that acts takes it back as
//! `if_revision` and is refused, with what changed, when the UI is no longer
//! the one the client decided on.
//!
//! Nothing is computed until a client asks for a revision or gives one.

use super::tree_diff;
use iron_engine_core::core::accessibility::AccessibilityTree;
use iron_engine_core::inspector::Snapshot;
use std::collections::VecDeque;

/// Revisions whose structure is kept, to tell what changed since each.
pub(super) const KEPT: usize = 4;

/// Lines of change shown in a refusal.
const MAX_LINES: usize = 40;

#[derive(Default)]
pub(super) struct Revisions {
    /// The revision of the structure last looked at (0: none yet).
    current: u64,
    signature: u64,
    /// The structures of the last revisions, oldest first.
    kept: VecDeque<(u64, Snapshot)>,
}

fn mix(mut x: u64) -> u64 {
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// A number of the structure: the same for the same nodes, roles and
/// parents, in whatever order the tree keeps them.
fn signature(tree: &AccessibilityTree) -> u64 {
    let mut sum = mix(tree.nodes.len() as u64);
    for (id, node) in &tree.nodes {
        let role = node
            .role
            .short()
            .bytes()
            .fold(0u64, |hash, byte| mix(hash ^ u64::from(byte)));
        sum = sum.wrapping_add(mix(mix(id.0) ^ role));
    }
    for (parent, children) in &tree.children {
        for child in children {
            sum = sum.wrapping_add(mix(mix(parent.0).wrapping_add(child.0)));
        }
    }
    sum
}

impl Revisions {
    /// The revision of `tree`: a new one when its structure is not the one
    /// of the last look.
    pub(super) fn of(&mut self, tree: &AccessibilityTree) -> u64 {
        let now = signature(tree);
        if self.current == 0 || now != self.signature {
            self.current += 1;
            self.signature = now;
            if self.kept.len() >= KEPT {
                self.kept.pop_front();
            }
            self.kept.push_back((self.current, Snapshot::capture(tree)));
        }
        self.current
    }

    /// Lets go of the structures kept (a session ended). The number goes
    /// on, so a revision of before is still told from the ones to come.
    pub(super) fn forget_structures(&mut self) {
        self.kept = VecDeque::new();
    }

    /// The refusal of a call made for revision `given` (not the current one).
    pub(super) fn stale(&self, given: u64) -> String {
        let current = self.current;
        if given > current {
            return format!(
                "stale revision: this run of the app never gave revision {given} (the UI is at revision {current}). Nothing was done. Read the tree again (inspect_tree) and give the revision it answers"
            );
        }
        let structure = |revision: u64| {
            self.kept
                .iter()
                .find(|(kept, _)| *kept == revision)
                .map(|(_, snapshot)| snapshot)
        };
        let changed = match (structure(given), structure(current)) {
            (Some(old), Some(new)) => {
                let lines = tree_diff::structure_changes(old, new);
                let more = lines.len().saturating_sub(MAX_LINES);
                let mut text = format!(
                    "Changed since revision {given} (+ mounted, - unmounted, ~ moved or another role):\n"
                );
                for line in lines.iter().take(MAX_LINES) {
                    text.push_str(line);
                }
                if more > 0 {
                    text.push_str(&format!("... and {more} more\n"));
                }
                text
            }
            _ => format!(
                "What changed since revision {given} is no longer kept (the last {KEPT} revisions are).\n"
            ),
        };
        format!(
            "stale revision: the call was made for revision {given} and the UI is at revision {current}. Nothing was done.\n{changed}Read the tree again (inspect_tree), or repeat the call with \"if_revision\": {current} if the change does not matter to it"
        )
    }
}

/// `text` with the revision in it: a field of a JSON object, or a last line
/// of a text answer.
pub(super) fn with_revision(text: String, revision: u64) -> String {
    match text.strip_prefix('{') {
        Some(rest) if rest.trim_start().starts_with('}') => {
            format!("{{\"revision\":{revision}{rest}")
        }
        Some(rest) => format!("{{\"revision\":{revision},{rest}"),
        None if text.is_empty() || text.ends_with('\n') => format!("{text}revision {revision}\n"),
        None => format!("{text}\nrevision {revision}\n"),
    }
}
