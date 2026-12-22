//! The layout nodes of a container's children, kept by child.
//!
//! A container asks its children for their layout one after the other, and
//! the engine hands out the retained nodes in that same order. With the list
//! of children changed, that order alone would give every child after the
//! change the nodes of another one. [`ChildSlots`] remembers which nodes each
//! child had, so that a child keeps its own wherever it is now, a new child
//! takes those of one that is gone (or new ones), and the rest is released.

use super::{Widget, WidgetId};
use crate::core::id_hash::IdBuildHasher;
use crate::css::values::CssContext;
use crate::layout::{LayoutEngine, NodeId, SlotSpan};
use std::collections::{HashMap, HashSet};

/// See the module.
#[derive(Debug, Default)]
pub(crate) struct ChildSlots {
    entries: Vec<(WidgetId, Option<(SlotSpan, NodeId)>)>,
}

impl ChildSlots {
    /// Lays the children out in order and fills `nodes` with their roots.
    ///
    /// With `keep_clean` (nothing the container gives its children changed) a
    /// clean child is not even asked: its nodes come back as they are.
    pub(crate) fn lay_out(
        &mut self,
        children: &mut [Box<dyn Widget>],
        nodes: &mut Vec<NodeId>,
        keep_clean: bool,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) {
        let before = std::mem::take(&mut self.entries);
        self.entries.reserve(children.len());
        nodes.clear();
        let same = before.len() == children.len()
            && before
                .iter()
                .zip(children.iter())
                .all(|(b, c)| b.0 == c.id());
        // Only a list that changed needs to look its children up.
        let mut had = HashMap::<_, _, IdBuildHasher>::default();
        let mut gone = Vec::new();
        if !same && !before.is_empty() {
            let now: HashSet<_, IdBuildHasher> = children.iter().map(|c| c.id()).collect();
            for (id, kept) in &before {
                if now.contains(id) {
                    had.insert(*id, *kept);
                } else if let Some((span, _)) = kept {
                    gone.push(*span);
                }
            }
        }
        let mut gone = gone.into_iter();
        for (index, child) in children.iter_mut().enumerate() {
            let start = engine.slot_cursor();
            let id = child.id();
            let own = if same {
                before.get(index).and_then(|entry| entry.1)
            } else {
                had.remove(&id).flatten()
            };
            let kept = own.filter(|(span, _)| {
                keep_clean
                    && child.retained_layout()
                    && child.layout_clean()
                    && engine.reuse_span(span)
            });
            let node = match kept {
                Some((_, node)) => node,
                // The first layout has nobody's nodes to keep apart.
                None if before.is_empty() => child.laid_out(engine, ctx),
                None => {
                    let own = own.map(|(span, _)| span).or_else(|| gone.next());
                    let fence = engine.begin_child(own.as_ref());
                    let node = child.laid_out(engine, ctx);
                    engine.end_child(fence);
                    node
                }
            };
            nodes.push(node);
            self.entries
                .push((id, engine.span_since(start).map(|span| (span, node))));
        }
        for span in gone {
            engine.retire_span(&span);
        }
    }
}
