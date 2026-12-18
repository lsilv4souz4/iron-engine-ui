//! Drag and drop of nodes, shared by [`Md3TreeView`] and the
//! treegrid. The widgets own the pointer and the geometry; this module
//! holds the state machine (press, slop, target, auto-expand, auto-scroll),
//! the target rules and the overlay feedback.
//!
//! An active drag is a session of
//! [`drag_drop`](iron_engine_core::core::drag_drop) whose payload is a
//! [`TreeNodeDrag`], so a node can also be dropped on any target outside the
//! tree that takes that type. A drop on a row of the tree itself stays the
//! tree's own move.

use super::*;
use iron_controls::widget_kit::expressive_support::state_layer;
use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::drag_drop::{
    accept_drag, drag_source, drag_target, drag_threshold_dp, release_unrouted_drag, start_drag,
    DragData, DragEffect, DragPreview, DragStart,
};

/// Where a dragged node lands relative to the target row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropPosition {
    /// As the previous sibling of the target.
    Before,
    /// As the last child of the target (which expands).
    Inside,
    /// As the next sibling of the target.
    After,
}

/// A drop that happened: `node` lands at `position` relative to `target`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeDrop {
    /// The dragged node.
    pub node: NodeId,
    /// The row it was dropped on.
    pub target: NodeId,
    /// Before, inside or after `target`.
    pub position: DropPosition,
}

/// The payload of a node dragged out of a tree view or a tree grid: what a
/// drop target outside the tree receives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeNodeDrag {
    /// The tree the node comes from.
    pub tree: WidgetId,
    /// The dragged node.
    pub node: NodeId,
    /// The node's label.
    pub label: String,
}

pub(crate) type DropCallback = Rc<dyn Fn(TreeDrop)>;

/// Hovering `Inside` a collapsed branch this long expands it (seconds).
pub(crate) const AUTO_EXPAND_SECONDS: f32 = 0.6;
/// Band at the top and bottom of the viewport that scrolls while the
/// pointer stays in it (dp), and its speed (dp per second).
pub(crate) const AUTO_SCROLL_EDGE: f32 = 32.0;
pub(crate) const AUTO_SCROLL_SPEED: f32 = 480.0;
/// Opacity of the ghost that follows the pointer.
const GHOST_OPACITY: f32 = 0.75;

/// A press on a row that may become a drag.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TreeDragState {
    /// The dragged node.
    pub(crate) node: NodeId,
    /// Where the press happened.
    pub(crate) start: (f32, f32),
    /// Pointer now.
    pub(crate) pointer: (f32, f32),
    /// Past the slop: the ghost shows and the widget captures the pointer.
    pub(crate) active: bool,
    /// Current drop target, when the pointer is over a valid row.
    pub(crate) target: Option<(NodeId, DropPosition)>,
    /// Time spent over the same `Inside` target (auto-expand).
    pub(crate) hover_seconds: f32,
}

impl TreeDragState {
    pub(crate) fn new(node: NodeId, x: f32, y: f32) -> Self {
        Self {
            node,
            start: (x, y),
            pointer: (x, y),
            active: false,
            target: None,
            hover_seconds: 0.0,
        }
    }

    /// The pointer moved to (`x`, `y`): past the system's drag distance the
    /// drag is active (the session of `tree` starts) and the target is `hit`
    /// (visible row and how far down it, 0..1). Returns whether the drag is
    /// active.
    pub(crate) fn moved(
        &mut self,
        tree: WidgetId,
        shared: &TreeShared,
        x: f32,
        y: f32,
        hit: impl Fn(f32, f32) -> Option<(usize, f32)>,
    ) -> bool {
        self.pointer = (x, y);
        if !self.active {
            let (dx, dy) = (x - self.start.0, y - self.start.1);
            let slop = drag_threshold_dp();
            if dx.abs() < slop && dy.abs() < slop {
                return false;
            }
            self.active = true;
            let label = shared.provider.label(self.node);
            let data = DragData::new(TreeNodeDrag {
                tree,
                node: self.node,
                label: label.clone(),
            })
            .with_label(label);
            // The tree paints the ghost of the row itself.
            start_drag(
                tree,
                LogicalPoint::new(x, y),
                DragStart::new(data)
                    .with_effects(DragEffect::Move)
                    .with_preview(DragPreview::SourcePainted),
            );
        }
        let next = hit(x, y).and_then(|(index, frac)| shared.drop_target(self.node, index, frac));
        if next != self.target {
            self.target = next;
            self.hover_seconds = 0.0;
        }
        true
    }

    /// One frame while active: scrolls at the edges of `viewport` through
    /// `scroll_by` and returns the branch to expand, when the pointer rested
    /// `Inside` a collapsed one long enough.
    pub(crate) fn tick(
        &mut self,
        shared: &TreeShared,
        dt: f32,
        viewport: LayoutRect,
        scroll_by: impl FnOnce(f32),
    ) -> Option<NodeId> {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.1)
        } else {
            0.0
        };
        let y = self.pointer.1;
        let top = viewport.y + AUTO_SCROLL_EDGE;
        let bottom = viewport.y + viewport.height - AUTO_SCROLL_EDGE;
        if viewport.height > 2.0 * AUTO_SCROLL_EDGE {
            if y < top {
                scroll_by(-AUTO_SCROLL_SPEED * dt * ((top - y) / AUTO_SCROLL_EDGE).min(1.0));
            } else if y > bottom {
                scroll_by(AUTO_SCROLL_SPEED * dt * ((y - bottom) / AUTO_SCROLL_EDGE).min(1.0));
            }
        }
        let Some((target, DropPosition::Inside)) = self.target else {
            self.hover_seconds = 0.0;
            return None;
        };
        if shared.expanded.contains(&target) || !shared.is_branch(target) {
            self.hover_seconds = 0.0;
            return None;
        }
        self.hover_seconds += dt;
        (self.hover_seconds >= AUTO_EXPAND_SECONDS).then(|| {
            self.hover_seconds = 0.0;
            target
        })
    }

    /// The session asks `tree` whether it takes the payload at (`x`, `y`):
    /// it does while its own node is over a row it can land on. Returns
    /// whether the question was the tree's to answer.
    pub(crate) fn asked(
        &self,
        tree: WidgetId,
        shared: &TreeShared,
        x: f32,
        y: f32,
        hit: impl Fn(f32, f32) -> Option<(usize, f32)>,
    ) -> bool {
        if !self.active || drag_source() != Some(tree) {
            return false;
        }
        let lands = hit(x, y)
            .and_then(|(index, frac)| shared.drop_target(self.node, index, frac))
            .is_some();
        if lands {
            accept_drag(tree, DragEffect::Move);
        }
        lands
    }

    /// The pointer was released or the drag was abandoned by `tree` itself:
    /// a session no interaction manager routes ends here.
    pub(crate) fn released(&self, tree: WidgetId) {
        if self.active {
            release_unrouted_drag(tree);
        }
    }

    /// The drop this drag would make now: none when a target outside the
    /// tree took the payload.
    pub(crate) fn drop(&self, tree: WidgetId) -> Option<TreeDrop> {
        if drag_target().is_some_and(|target| target != tree) {
            return None;
        }
        let (target, position) = self.target?;
        Some(TreeDrop {
            node: self.node,
            target,
            position,
        })
    }

    /// Paints the feedback: a line before or after the target row, a tint
    /// inside it, and a ghost of the source row following the pointer.
    /// `row_rect` gives the on-screen rectangle of a visible row (none when it
    /// is not on screen); `inset` is the x where the target row's content
    /// starts.
    pub(crate) fn paint(
        &self,
        shared: &TreeShared,
        row_rect: impl Fn(usize) -> Option<LayoutRect>,
        inset: impl Fn(&FlatRow) -> f32,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if !self.active {
            return;
        }
        let sc = theme.scheme();
        if let Some((target, position)) = self.target {
            if let Some((rect, row)) = shared
                .rows
                .position(target)
                .and_then(|i| Some((row_rect(i)?, shared.rows.get(i)?)))
            {
                let x = rect.x + inset(&row);
                let mark = match position {
                    DropPosition::Before => {
                        LayoutRect::new(x, rect.y - 1.0, rect.width - inset(&row), 2.0)
                    }
                    DropPosition::After => LayoutRect::new(
                        x,
                        rect.y + rect.height - 1.0,
                        rect.width - inset(&row),
                        2.0,
                    ),
                    DropPosition::Inside => rect,
                };
                let (bg, state) = if position == DropPosition::Inside {
                    ([0.0; 4], state_layer(sc.primary, theme.state_layers().drag))
                } else {
                    (sc.primary.to_linear_f32_rgba(), [0.0; 4])
                };
                out.push(GpuPrimitiveInstance {
                    bounds: mark.to_array(),
                    clip_bounds: clip.intersect(mark).to_array(),
                    corner_radii: [1.0; 4], // geometry: drop line
                    bg_color: bg,
                    state_color: state,
                    ..Default::default()
                });
            }
        }
        // The ghost: the source row, where it was pressed, moved with the pointer.
        if let Some(source) = shared.rows.position(self.node).and_then(row_rect) {
            let (dx, dy) = (self.pointer.0 - self.start.0, self.pointer.1 - self.start.1);
            let ghost = LayoutRect::new(source.x + dx, source.y + dy, source.width, source.height);
            let mut color = sc.secondary_container.to_linear_f32_rgba();
            color[3] *= GHOST_OPACITY;
            out.push(GpuPrimitiveInstance {
                bounds: ghost.to_array(),
                clip_bounds: clip.to_array(),
                corner_radii: [source.height * 0.5; 4],
                bg_color: color,
                shadow_data: [2.0, 6.0, 0.0, 0.2],
                ..Default::default()
            });
        }
    }

    /// Where the ghost's label goes: the source row rectangle moved with
    /// the pointer (the widget draws the label with its own text style).
    pub(crate) fn ghost_rect(&self, source: LayoutRect) -> LayoutRect {
        let (dx, dy) = (self.pointer.0 - self.start.0, self.pointer.1 - self.start.1);
        LayoutRect::new(source.x + dx, source.y + dy, source.width, source.height)
    }
}

impl TreeShared {
    /// Drop target for the dragged `node` over visible row `index`, `frac`
    /// of the way down the row (0..1): the top quarter is `Before`, the
    /// bottom quarter `After`, the middle `Inside`. `None` on the node
    /// itself or one of its (visible) descendants.
    pub(crate) fn drop_target(
        &self,
        node: NodeId,
        index: usize,
        frac: f32,
    ) -> Option<(NodeId, DropPosition)> {
        let row = self.rows.get(index)?;
        if row.id == node {
            return None;
        }
        let mut at = self.rows.parent_of(index);
        while let Some(p) = at {
            let parent = self.rows.get(p)?;
            if parent.id == node {
                return None;
            }
            at = self.rows.parent_of(p);
        }
        let position = if frac < 0.25 {
            DropPosition::Before
        } else if frac > 0.75 {
            DropPosition::After
        } else {
            DropPosition::Inside
        };
        Some((row.id, position))
    }

    /// The keyboard move of the node at visible row `index`: Ctrl+Up
    /// before the previous sibling, Ctrl+Down after the next one, Ctrl+Right
    /// inside the previous sibling (indent), Ctrl+Left after the parent
    /// (outdent).
    pub(crate) fn keyboard_drop(&self, index: usize, key: KeyCode) -> Option<TreeDrop> {
        let row = self.rows.get(index)?;
        let siblings = self.rows.siblings_of(index);
        let at = siblings.iter().position(|i| *i == index)?;
        let sibling = |offset: isize| -> Option<NodeId> {
            let i = usize::try_from(at as isize + offset).ok()?;
            self.rows.get(*siblings.get(i)?).map(|r| r.id)
        };
        let (target, position) = match key {
            KeyCode::ArrowUp => (sibling(-1)?, DropPosition::Before),
            KeyCode::ArrowDown => (sibling(1)?, DropPosition::After),
            KeyCode::ArrowRight => (sibling(-1)?, DropPosition::Inside),
            KeyCode::ArrowLeft => (
                self.rows.get(self.rows.parent_of(index)?)?.id,
                DropPosition::After,
            ),
            _ => return None,
        };
        Some(TreeDrop {
            node: row.id,
            target,
            position,
        })
    }

    /// Asks the provider to move the node; on `Inside`, the target opens so
    /// the drop is visible. `true` when the provider accepted.
    pub(crate) fn apply_drop(&mut self, drop: TreeDrop, reduced: bool) -> bool {
        // The cached children of the old parent, the target and its parent
        // are stale after the move.
        let old_parent = self
            .rows
            .position(drop.node)
            .and_then(|i| self.rows.parent_of(i))
            .and_then(|p| self.rows.get(p))
            .map(|r| r.id);
        let target_parent = self
            .rows
            .position(drop.target)
            .and_then(|i| self.rows.parent_of(i))
            .and_then(|p| self.rows.get(p))
            .map(|r| r.id);
        if !self
            .provider
            .move_node(drop.node, drop.target, drop.position)
        {
            return false;
        }
        if drop.position == DropPosition::Inside {
            self.set_expanded(drop.target, true, reduced);
        }
        self.sorted.clear();
        for stale in [Some(drop.target), old_parent, target_parent]
            .into_iter()
            .flatten()
        {
            self.loaded.remove(&stale);
        }
        true
    }

    /// Text announced after a move: "`node` moved to `target`".
    pub(crate) fn moved_text(&self, drop: TreeDrop, strings: &UiStrings) -> String {
        iron_engine_core::locale::fill(
            strings.tree_node_moved_template,
            &[
                self.provider.label(drop.node).as_str(),
                self.provider.label(drop.target).as_str(),
            ],
        )
    }
}
