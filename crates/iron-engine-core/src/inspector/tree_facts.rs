//! What the auditor reads in the tree beyond the nodes of a
//! [`Snapshot`](super::Snapshot): scrolling, composites, cut parts, finger
//! areas and what is drawn over what.

use std::collections::{HashMap, HashSet};

use super::snapshot::{NodeView, Rect};
use super::stack::{self, Boxes, Place};
use crate::core::accessibility::{AccessibilityTree, AccessibleScroll};
use crate::core::widget::WidgetId;
use crate::layout::LayoutRect;

fn rect_of(r: LayoutRect) -> Rect {
    Rect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    }
}

/// Facts of a tree by node id. Empty (`known` false) when only a snapshot is
/// audited; the rules then judge by the rectangles alone.
#[derive(Debug, Default)]
pub(super) struct TreeFacts {
    /// The facts come from a tree.
    pub(super) known: bool,
    /// Nodes that scroll their content, and how far, in window units.
    pub(super) scroll: HashMap<u64, AccessibleScroll>,
    /// Part of a component without a widget of its own (a step, a calendar
    /// day, a slider thumb) to that component.
    pub(super) part_of: HashMap<u64, u64>,
    /// Composite that keeps the focus to its current item.
    pub(super) current_item: HashMap<u64, u64>,
    /// Whole rectangle of the nodes their viewport cuts.
    whole: HashMap<u64, Rect>,
    /// Drawn box and finger's box of the parts whose component declares them.
    finger: HashMap<u64, (Rect, LayoutRect)>,
    /// Node without a hit box to the component whose parts it groups (the
    /// panel of a sheet), which has one.
    groups: HashMap<u64, WidgetId>,
    /// The boxes of the widgets in the hit test's stack.
    stack: HashMap<u64, Boxes>,
}

impl TreeFacts {
    pub(super) fn of(tree: &AccessibilityTree) -> Self {
        // A component may publish its parts and no node of its own.
        let owners = tree.virtual_owners.values();
        let widgets: HashSet<WidgetId> = tree.nodes.keys().chain(owners).copied().collect();
        let mut facts = Self {
            known: true,
            part_of: tree
                .virtual_owners
                .iter()
                .map(|(part, owner)| (part.0, owner.0))
                .collect(),
            stack: stack::boxes(|id: WidgetId| widgets.contains(&id)),
            ..Self::default()
        };
        for (group, inside) in &tree.children {
            let owner = inside.iter().find_map(|id| tree.virtual_owners.get(id));
            if let Some(owner) = owner.filter(|_| {
                !facts.stack.contains_key(&group.0) && !facts.part_of.contains_key(&group.0)
            }) {
                facts.groups.insert(group.0, *owner);
            }
        }
        for node in tree.nodes.values() {
            let id = node.id.0;
            if let Some(scroll) = node.scroll_in_window() {
                facts.scroll.insert(id, scroll);
            }
            if let Some(item) = node.active_descendant {
                facts.current_item.insert(id, item.0);
            }
            let r = node.whole_bounds();
            if r != node.bounds {
                facts.whole.insert(id, rect_of(r));
            }
            if let Some((drawn, finger)) = node.finger_area() {
                facts.finger.insert(id, (rect_of(drawn), finger));
            }
        }
        facts
    }

    /// The box of `node` that is seen and aimed at: the drawing its component
    /// declares, or its whole rectangle.
    pub(super) fn drawn(&self, node: &NodeView) -> Rect {
        let declared = self.finger.get(&node.id).map(|(drawn, _)| *drawn);
        declared.unwrap_or_else(|| self.whole(node))
    }

    /// What a finger reaches of `node`, when its component says so.
    pub(super) fn declared_finger(&self, node: &NodeView) -> Option<LayoutRect> {
        self.finger.get(&node.id).map(|(_, finger)| *finger)
    }

    /// Where `node` stands in the stack: in the box of its widget, or of the
    /// component it is a part of. `None` when no hit boxes came with the tree.
    pub(super) fn place(&self, node: &NodeView) -> Option<Place> {
        let part_of = self.part_of.get(&node.id).copied();
        let group_of = || self.groups.get(&node.id).map(|owner| owner.0);
        let widget = part_of.or_else(group_of).unwrap_or(node.id);
        let b = node.bounds;
        let boxes = self.stack.get(&widget)?;
        Some(boxes.holding(&LayoutRect::new(b.x, b.y, b.width, b.height)))
    }

    /// Whether the scrolling of `area`, an ancestor of `node`, moves it: a
    /// sheet over the page stays where it is.
    pub(super) fn is_moved_by(&self, node: &NodeView, area: &NodeView) -> bool {
        let places = self.place(node).zip(self.base_place(area.id));
        self.part_of.get(&node.id) == Some(&area.id)
            || !places.is_some_and(|(n, a)| n.is_over_the_window_of(&a))
    }

    /// The box of the widget `id` itself, under what it draws over the page.
    pub(super) fn base_place(&self, id: u64) -> Option<Place> {
        self.stack.get(&id).map(|boxes| boxes.lowest)
    }

    /// The rectangle of `node`, with what its viewport cuts off.
    pub(super) fn whole(&self, node: &NodeView) -> Rect {
        self.whole.get(&node.id).copied().unwrap_or(node.bounds)
    }
}
