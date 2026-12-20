//! # UI Accessibility and Semantics (Task 24)
//!
//! The semantic types live in `iron-semantics` (E2), below the platforms, so a
//! platform backend reads the tree without depending on the core. This module
//! re-exports them and adds what needs the core's text shaping.

pub use iron_semantics::accessibility::*;

use crate::core::widget::WidgetId;
use crate::layout::engine::LayoutRect;

/// Text geometry of an [`AccessibleText`] measured with the core's shaper.
pub trait AccessibleTextLayout {
    /// Origins are logical line boxes; text is already redacted for passwords.
    fn layout_geometry(
        &mut self,
        origins: &[LayoutRect],
        font_size: u32,
        extra_ids: &std::cell::RefCell<Vec<WidgetId>>,
    );
    /// Like [`Self::layout_geometry`], for only the given lines: each is
    /// (stable run ID, line text with its hard break `\n` if it has one,
    /// global grapheme offset of its start, line box). Lines left out get
    /// no fragment, so a long text costs only the lines passed (the ones on
    /// screen), not a split and a shape of every line.
    fn layout_line_geometry(
        &mut self,
        lines: &[(WidgetId, &str, usize, LayoutRect)],
        font_size: u32,
        extra_ids: &std::cell::RefCell<Vec<WidgetId>>,
    );
}

impl AccessibleTextLayout for AccessibleText {
    /// Origins are logical line boxes; text is already redacted for passwords.
    fn layout_geometry(
        &mut self,
        origins: &[LayoutRect],
        font_size: u32,
        extra_ids: &std::cell::RefCell<Vec<WidgetId>>,
    ) {
        let runs = self.runs();
        let lines: Vec<_> = runs
            .iter()
            .zip(origins)
            .map(|((id, value, start), origin)| (*id, value.as_str(), *start, *origin))
            .collect();
        self.layout_line_geometry(&lines, font_size, extra_ids);
    }
    /// Like [`Self::layout_geometry`], for only the given lines: each is
    /// (stable run ID, line text with its hard break `\n` if it has one,
    /// global grapheme offset of its start, line box). Lines left out get
    /// no fragment, so a long text costs only the lines passed (the ones on
    /// screen), not a split and a shape of every line.
    fn layout_line_geometry(
        &mut self,
        lines: &[(WidgetId, &str, usize, LayoutRect)],
        font_size: u32,
        extra_ids: &std::cell::RefCell<Vec<WidgetId>>,
    ) {
        use crate::text::layout::{CaretAffinity, GraphemeMetrics, TextLayout};
        use unicode_segmentation::UnicodeSegmentation;
        self.geometry.clear();
        let mut ids = extra_ids.borrow_mut();
        let mut extra = 0;
        for &(base, value, start, origin) in lines {
            let glyph_text = value.strip_suffix('\n').unwrap_or(value);
            let layout = TextLayout::shape(glyph_text, font_size);
            let mut metrics = layout.grapheme_metrics().to_vec();
            if value.ends_with('\n') {
                metrics.push(GraphemeMetrics {
                    x: layout
                        .caret(
                            crate::text::grapheme_count(glyph_text),
                            CaretAffinity::Trailing,
                        )
                        .x,
                    width: 0.0,
                    rtl: metrics.last().is_some_and(|m| m.rtl),
                });
            }
            let graphemes: Vec<_> = value.graphemes(true).collect();
            if metrics.len() != graphemes.len() {
                continue;
            }
            let mut first: usize = 0;
            let mut fragment = 0;
            loop {
                let mut end = first.saturating_add(1).min(metrics.len());
                while let (Some(cur), Some(head), Some(prev)) = (
                    metrics.get(end),
                    metrics.get(first),
                    end.checked_sub(1).and_then(|p| metrics.get(p)),
                ) {
                    let continues = cur.rtl == head.rtl
                        && (if head.rtl {
                            cur.x <= prev.x + 0.001
                        } else {
                            cur.x >= prev.x - 0.001
                        });
                    if !continues {
                        break;
                    }
                    end += 1;
                }
                let id = if fragment == 0 {
                    base
                } else {
                    if ids.len() <= extra {
                        ids.push(WidgetId::next());
                    }
                    let id = ids.get(extra).copied().unwrap_or(base);
                    extra += 1;
                    id
                };
                let cells = metrics.get(first..end).unwrap_or_default();
                let left = cells.iter().map(|m| m.x).reduce(f32::min).unwrap_or(0.0);
                let right = cells
                    .iter()
                    .map(|m| m.x + m.width)
                    .reduce(f32::max)
                    .unwrap_or(left);
                let rtl = cells.first().is_some_and(|m| m.rtl);
                self.geometry.push(AccessibleTextRunGeometry {
                    id,
                    value: graphemes
                        .get(first..end)
                        .map(|g| g.concat())
                        .unwrap_or_default(),
                    start: start + first,
                    bounds: LayoutRect::new(
                        origin.x + left,
                        origin.y,
                        (right - left).max(0.0),
                        origin.height,
                    ),
                    positions: cells
                        .iter()
                        .map(|m| {
                            if rtl {
                                right - m.x - m.width
                            } else {
                                m.x - left
                            }
                        })
                        .collect(),
                    widths: cells.iter().map(|m| m.width).collect(),
                    rtl,
                    transform: iron_semantics::geometry::Affine2::IDENTITY,
                });
                fragment += 1;
                if end == metrics.len() {
                    break;
                }
                first = end;
            }
        }
        // Removed fragments release cached IDs; surviving slots stay stable.
        ids.truncate(extra);
    }
}

/// Builds an [`AccessibilityTree`] from the widget tree (needs the core's
/// [`Widget`](crate::core::widget::Widget), so it lives here, not with the type).
pub trait AccessibilityTreeBuild: Sized {
    /// A modal hides the background semantic controls, retaining only the scope
    /// and its ancestor chain to the native root.
    fn restrict_to_scope(&mut self, scope: &crate::core::interaction::KeyboardFocusScope);
    /// Builds a full snapshot of the accessibility tree from the widget root and the layout box_map.
    fn build_from_tree(
        root: &dyn crate::core::widget::Widget,
        box_map: &std::collections::HashMap<WidgetId, LayoutRect>,
    ) -> Self;
    /// Native hosts pass hit geometry so virtual semantic children are computed
    /// locally and then transformed, rather than laid out inside a rotated AABB.
    fn build_from_tree_with_hits(
        root: &dyn crate::core::widget::Widget,
        box_map: &std::collections::HashMap<WidgetId, LayoutRect>,
        hits: &[crate::core::interaction::WidgetHitBox],
    ) -> Self;
}

impl AccessibilityTreeBuild for AccessibilityTree {
    /// A modal hides the background semantic controls, retaining only the scope
    /// and its ancestor chain to the native root.
    fn restrict_to_scope(&mut self, scope: &crate::core::interaction::KeyboardFocusScope) {
        let mut keep: std::collections::HashSet<_> = scope
            .members
            .iter()
            .copied()
            .chain(std::iter::once(scope.owner))
            .collect();
        loop {
            let before = keep.len();
            for (child, owner) in &self.virtual_owners {
                if keep.contains(owner) {
                    keep.insert(*child);
                }
            }
            for (parent, children) in &self.children {
                if children.iter().any(|id| keep.contains(id)) {
                    keep.insert(*parent);
                }
            }
            if before == keep.len() {
                break;
            }
        }
        if let Some(root) = &self.root {
            keep.insert(root.id);
        }
        self.nodes.retain(|id, _| keep.contains(id));
        self.virtual_owners
            .retain(|id, owner| keep.contains(id) && keep.contains(owner));
        self.children.retain(|parent, _| keep.contains(parent));
        for children in self.children.values_mut() {
            children.retain(|id| keep.contains(id));
        }
    }

    /// Builds a full snapshot of the accessibility tree from the widget root and the layout box_map.
    fn build_from_tree(
        root: &dyn crate::core::widget::Widget,
        box_map: &std::collections::HashMap<WidgetId, LayoutRect>,
    ) -> Self {
        <Self as AccessibilityTreeBuild>::build_from_tree_with_hits(root, box_map, &[])
    }
    /// Native hosts pass hit geometry so virtual semantic children are computed
    /// locally and then transformed, rather than laid out inside a rotated AABB.
    fn build_from_tree_with_hits(
        root: &dyn crate::core::widget::Widget,
        box_map: &std::collections::HashMap<WidgetId, LayoutRect>,
        hits: &[crate::core::interaction::WidgetHitBox],
    ) -> Self {
        let geometry: std::collections::HashMap<_, _> = hits
            .iter()
            .filter_map(|h| {
                h.geometry.as_ref().map(|g| {
                    (
                        h.id,
                        if g.matrix.inverse().is_some() && g.clips.len() <= 32 {
                            (h.rect, g.matrix.affine_near(h.rect))
                        } else {
                            (
                                LayoutRect::default(),
                                iron_semantics::geometry::Affine2::IDENTITY,
                            )
                        },
                    )
                })
            })
            .collect();
        let mut tree = AccessibilityTree::new();
        let root_rect = box_map.get(&root.id()).copied().unwrap_or_default();
        let (local, matrix) = geometry
            .get(&root.id())
            .copied()
            .unwrap_or((root_rect, iron_semantics::geometry::Affine2::IDENTITY));
        let mut root_node = root
            .accessible_node(local)
            .unwrap_or_else(|| AccessibleNode::new(root.id(), AccessibilityRole::Window, local));
        root_node.bounds = matrix.bounds(root_node.bounds);
        if let Some(text) = &mut root_node.text {
            text.transform_geometry(matrix);
        }
        tree.insert_node(root_node, None);
        collect_recursive(root, root.id(), box_map, &geometry, &mut tree);
        tree
    }
}

/// The node virtual node `id` nests in, among the virtual nodes of one
/// widget (`parents`: each node's declared parent): its declared parent when
/// that is one of them and the chain up from it ends; `None` (directly under
/// the widget) otherwise, so a missing parent or a cycle cannot detach nodes
/// from the tree.
fn virtual_parent(
    parents: &std::collections::HashMap<WidgetId, Option<WidgetId>>,
    id: WidgetId,
) -> Option<WidgetId> {
    let parent = (*parents.get(&id)?).filter(|p| parents.contains_key(p))?;
    let mut at = parent;
    for _ in 0..parents.len() {
        match parents.get(&at).copied().flatten() {
            Some(next) if next == id || next == at => return None,
            Some(next) if parents.contains_key(&next) => at = next,
            _ => return Some(parent),
        }
    }
    None
}

fn collect_recursive(
    widget: &dyn crate::core::widget::Widget,
    parent_id: WidgetId,
    box_map: &std::collections::HashMap<WidgetId, LayoutRect>,
    geometry: &std::collections::HashMap<WidgetId, (LayoutRect, iron_semantics::geometry::Affine2)>,
    tree: &mut AccessibilityTree,
) {
    let rect = box_map.get(&widget.id()).copied().unwrap_or_default();
    let (rect, matrix) = geometry
        .get(&widget.id())
        .copied()
        .unwrap_or((rect, iron_semantics::geometry::Affine2::IDENTITY));
    let nodes = widget.virtual_accessibility_nodes(rect);
    let parents: std::collections::HashMap<WidgetId, Option<WidgetId>> =
        nodes.iter().map(|n| (n.id, n.virtual_parent)).collect();
    for mut node in nodes {
        node.bounds = matrix.bounds(node.bounds);
        if let Some(text) = &mut node.text {
            text.transform_geometry(matrix);
        }
        tree.virtual_owners.insert(node.id, widget.id());
        let parent = virtual_parent(&parents, node.id).unwrap_or(parent_id);
        tree.insert_node(node, Some(parent));
    }
    widget.visit_semantic_children(&mut |child| {
        let child_id = child.id();
        let rect = box_map.get(&child_id).copied().unwrap_or_default();
        let (rect, matrix) = geometry
            .get(&child_id)
            .copied()
            .unwrap_or((rect, iron_semantics::geometry::Affine2::IDENTITY));
        let next_parent = if let Some(mut node) = child.accessible_node(rect) {
            node.bounds = matrix.bounds(node.bounds);
            if let Some(text) = &mut node.text {
                text.transform_geometry(matrix);
            }
            tree.insert_node(node, Some(parent_id));
            child_id
        } else {
            parent_id
        };
        collect_recursive(child, next_parent, box_map, geometry, tree);
        std::ops::ControlFlow::Continue(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::widget::EventResponse;
    use crate::core::widget::Widget;
    use crate::css::values::CssContext;
    use crate::js::events::DomEvent;
    use crate::layout::engine::LayoutEngine;
    use crate::layout::NodeId;

    /// A composite that returns the given virtual nodes.
    #[derive(Debug)]
    struct Composite {
        id: WidgetId,
        nodes: Vec<AccessibleNode>,
    }

    impl Widget for Composite {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn layout(&mut self, engine: &mut LayoutEngine, _: &CssContext) -> NodeId {
            engine.fallback_leaf_node()
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &crate::core::theme::ThemeManager,
            _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
        ) {
        }
        fn handle_event(&mut self, _: &DomEvent, _: LayoutRect) -> EventResponse {
            EventResponse::Ignored
        }
        fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
            Some(AccessibleNode::new(
                self.id,
                AccessibilityRole::ComboBox,
                rect,
            ))
        }
        fn virtual_accessibility_nodes(&self, _: LayoutRect) -> Vec<AccessibleNode> {
            self.nodes.clone()
        }
    }

    fn node(role: AccessibilityRole) -> AccessibleNode {
        AccessibleNode::new(WidgetId::next(), role, LayoutRect::default())
    }

    fn tree_of(widget: &Composite) -> AccessibilityTree {
        AccessibilityTree::build_from_tree(widget, &std::collections::HashMap::new())
    }

    fn kids(tree: &AccessibilityTree, id: WidgetId) -> Vec<WidgetId> {
        tree.children.get(&id).cloned().unwrap_or_default()
    }

    #[test]
    fn virtual_nodes_nest_under_the_virtual_parent_they_name() {
        let listbox = node(AccessibilityRole::ListBox);
        let group = node(AccessibilityRole::Group).with_virtual_parent(listbox.id);
        let first = node(AccessibilityRole::ListBoxOption).with_virtual_parent(group.id);
        let second = node(AccessibilityRole::ListBoxOption).with_virtual_parent(group.id);
        let loose = node(AccessibilityRole::ListBoxOption).with_virtual_parent(listbox.id);
        let ids = (listbox.id, group.id, first.id, second.id, loose.id);
        let widget = Composite {
            id: WidgetId::next(),
            // A child may come before its parent.
            nodes: vec![first, listbox, group, second, loose],
        };
        let tree = tree_of(&widget);
        assert_eq!(kids(&tree, widget.id), vec![ids.0]);
        assert_eq!(kids(&tree, ids.0), vec![ids.1, ids.4]);
        assert_eq!(kids(&tree, ids.1), vec![ids.2, ids.3]);
        // Actions still route to the widget.
        assert!([ids.0, ids.1, ids.2, ids.3, ids.4]
            .iter()
            .all(|id| tree.virtual_owners.get(id) == Some(&widget.id)));
    }

    #[test]
    fn a_missing_parent_or_a_cycle_falls_back_to_the_widget() {
        let a = node(AccessibilityRole::Group);
        let b = node(AccessibilityRole::Group).with_virtual_parent(a.id);
        let a = a.with_virtual_parent(b.id);
        let selfish = node(AccessibilityRole::Group);
        let selfish = selfish.clone().with_virtual_parent(selfish.id);
        let stray = node(AccessibilityRole::ListBoxOption).with_virtual_parent(WidgetId::next());
        let plain = node(AccessibilityRole::Button);
        let ids = [a.id, b.id, selfish.id, stray.id, plain.id];
        let widget = Composite {
            id: WidgetId::next(),
            nodes: vec![a, b, selfish, stray, plain],
        };
        let tree = tree_of(&widget);
        assert_eq!(kids(&tree, widget.id), ids.to_vec());
    }
}
