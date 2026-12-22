//! The layout boxes of a frame in which little changed.
//!
//! Collecting the box of every widget, and offering them to every widget,
//! was a good part of the time of a frame that changes one row of a long
//! list, and most of it when the list only scrolls. The boxes of the last
//! layout are kept instead, and only what changed is walked:
//!
//! - a scroll moves every box below the widget that scrolls by the same
//!   distance. When the content is the same ([`ScrollMarks`]), its boxes are
//!   moved;
//! - a subtree that was not laid out again ([`LayoutEngine::reuse_span`]) and
//!   in which the solver changed nothing has the boxes it had, or all of them
//!   moved with it.
//!
//! In both, the widgets to which their place makes no difference
//! ([`Widget::ignores_position`]) are not visited.
//!
//! [`ScrollMarks`]: crate::core::dirty::ScrollMarks

use super::tree::shares_node;
use super::{Widget, WidgetId};
use crate::core::id_hash::IdBuildHasher;
use crate::layout::engine::LayoutBoxes;
use crate::layout::engine::{LayoutEngine, LayoutRect};
use crate::layout::{NodeId, Point};
use std::cell::RefCell;
use std::collections::HashSet;

iron_thread_store::thread_store! {
    /// The topmost widgets of the subtrees the current layout did not visit.
    static MOVED: RefCell<HashSet<WidgetId, IdBuildHasher>> = RefCell::default();
}

/// Times the boxes are moved before they are collected again: each move
/// rounds, and this keeps the sum far below a pixel.
const MOVES: u8 = 32;

/// Farthest a moved box may be from where the layout puts it, in dp.
const SLACK: f32 = 0.01;

/// Every widget is visited again.
pub(super) fn forget() {
    MOVED.with(|m| m.borrow_mut().clear());
}

fn only_moved(widget: &dyn Widget) -> bool {
    MOVED.with(|m| {
        let moved = m.borrow();
        !moved.is_empty() && moved.contains(&widget.id())
    })
}

/// [`Widget::prepare_layout`] as a parent calls it on a child: skipped when
/// the child only moved since the last layout and its place makes no
/// difference to it ([`Widget::ignores_position`]).
pub fn prepare_child(child: &mut dyn Widget, boxes: &LayoutBoxes) -> bool {
    !only_moved(child) && child.prepare_layout(boxes)
}

/// [`Widget::update_layout_boxes`] as a parent calls it on a child: skipped
/// as in [`prepare_child`].
pub fn place_child(child: &mut dyn Widget, boxes: &LayoutBoxes) {
    if !only_moved(child) {
        child.update_layout_boxes(boxes);
    }
}

/// What a map of boxes was collected from.
#[derive(Debug)]
pub(crate) struct Collected {
    root: WidgetId,
    node: NodeId,
    /// The layout of the solver they are from.
    run: u32,
    /// Nodes made and released until then: with another count, some widget
    /// is new or gone, and the boxes are all collected again.
    nodes: (u64, u64),
    /// The widgets that scroll, with the layout of their content seen.
    contents: Vec<(WidgetId, u64)>,
    moves: u8,
    /// Boxes looked at again in a move; kept for its room.
    exact: Vec<(WidgetId, LayoutRect)>,
}

impl Collected {
    pub(super) fn new(root: WidgetId, node: NodeId, engine: &LayoutEngine) -> Self {
        let stats = engine.stats();
        Self {
            root,
            node,
            run: engine.solver_run(),
            nodes: (stats.nodes_created, stats.nodes_removed),
            contents: Vec::new(),
            moves: 0,
            exact: Vec::new(),
        }
    }

    pub(super) fn visit(&mut self, widget: &dyn Widget) {
        if let Some(marks) = widget.scroll_marks() {
            self.contents.push((widget.id(), marks.content_layout()));
        }
    }

    pub(super) fn run(&self) -> u32 {
        self.run
    }
}

/// Whether nothing happened to `child` and what is below it since `run`, but
/// for its place, which makes no difference to them.
fn left_alone(child: &dyn Widget, node: NodeId, run: u32, engine: &mut LayoutEngine) -> bool {
    engine.left_alone(node, run, || {
        // Of a wrapper and what it wraps, on one node, only one may have been
        // passed over.
        let wraps = (child.children().iter()).any(|inner| shares_node(child, inner.as_ref()));
        !wraps && child.ignores_position()
    })
}

/// Leaves `child`, whose box is collected all the same, out of what follows
/// this layout if it was [`left_alone`] since `run`.
pub(super) fn pass_over(child: &dyn Widget, node: NodeId, run: u32, engine: &mut LayoutEngine) {
    if left_alone(child, node, run, engine) {
        MOVED.with(|m| m.borrow_mut().insert(child.id()));
    }
}

/// A subtree to which its place makes no difference, found where it was.
struct Still<'a> {
    widget: &'a dyn Widget,
    node: NodeId,
    origin: Point,
}

struct Move<'a, 'e> {
    engine: &'e mut LayoutEngine,
    run: u32,
    boxes: &'e LayoutBoxes,
    last: &'e [(WidgetId, u64)],
    next: Collected,
    /// How far the subtrees left out moved, all of them alike.
    by: Option<(f32, f32)>,
    moved: Vec<WidgetId>,
    still: Vec<Still<'a>>,
}

/// How far `to` is from `from`, when only its place differs.
fn distance(from: LayoutRect, to: LayoutRect) -> Option<(f32, f32)> {
    let by = (to.x - from.x, to.y - from.y);
    let same = from.width == to.width && from.height == to.height;
    (same && by.0.is_finite() && by.1.is_finite()).then_some(by)
}

fn alike(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() <= SLACK && (a.1 - b.1).abs() <= SLACK
}

impl<'a> Move<'a, '_> {
    /// Leaves `widget` out if everything below it moved as the rest did.
    fn leave_out(&mut self, widget: &'a dyn Widget, node: NodeId, origin: Point) -> bool {
        if self.engine.changed_inside_since(node, self.run) || !widget.ignores_position() {
            return false;
        }
        let id = widget.id();
        let Some(rect) = self.engine.get_layout_rect(node, origin) else {
            return false;
        };
        let Some(by) = self.boxes.get(&id).and_then(|old| distance(*old, rect)) else {
            return false;
        };
        if by == (0.0, 0.0) {
            self.still.push(Still {
                widget,
                node,
                origin,
            });
            return true;
        }
        if self.by.is_none_or(|all| alike(all, by)) {
            self.by = Some(by);
            self.moved.push(id);
        } else {
            return false;
        }
        self.next.exact.push((id, rect));
        true
    }

    /// Whether `widget`, laid out by nobody, is where it was with all it
    /// holds. If only its place is another, its boxes must be collected but
    /// it needs no visit.
    fn stays(&mut self, widget: &'a dyn Widget, node: NodeId, origin: Point) -> bool {
        if !left_alone(widget, node, self.run, self.engine) {
            return false;
        }
        let id = widget.id();
        let rect = self.engine.get_layout_rect(node, origin);
        if rect.is_some() && self.boxes.get(&id).copied() == rect {
            self.still.push(Still {
                widget,
                node,
                origin,
            });
            return true;
        }
        self.moved.push(id);
        false
    }

    /// Collects the boxes of `widget` and below. `None` when a widget is not
    /// in the map: it took the nodes of another one.
    fn walk(&mut self, at: Still<'a>, inside: bool, shared: bool) -> Option<()> {
        let Still {
            widget,
            node,
            origin,
        } = at;
        let id = widget.id();
        let rect = self
            .engine
            .get_layout_rect(node, origin)
            .unwrap_or_default();
        if !self.boxes.contains_key(&id) {
            return None;
        }
        self.next.exact.push((id, rect));
        let children = widget.children();
        let marks = (!shared).then(|| widget.scroll_marks()).flatten();
        let inside = match marks {
            Some(marks) => {
                let now = (id, marks.content_layout());
                self.next.contents.push(now);
                self.last.contains(&now)
            }
            None => inside,
        };
        let (shift_x, shift_y) = widget.child_paint_offset();
        let mut walk = || {
            for (index, child) in children.iter().enumerate() {
                let child = child.as_ref();
                let wrapped = shares_node(widget, child);
                let (node, origin) = if wrapped {
                    (node, origin)
                } else {
                    let origin = Point {
                        x: rect.x + shift_x,
                        y: rect.y + shift_y,
                    };
                    (self.engine.child_at(node, index)?, origin)
                };
                // A wrapper shares its id with what it wraps: leaving out
                // the inner one would leave the wrapper out too.
                let out = !wrapped
                    && match inside {
                        true => self.leave_out(child, node, origin),
                        false => self.stays(child, node, origin),
                    };
                if out {
                    continue;
                }
                self.walk(
                    Still {
                        widget: child,
                        node,
                        origin,
                    },
                    inside,
                    wrapped,
                )?;
            }
            Some(())
        };
        match marks {
            Some(marks) => marks.inside(&mut walk),
            None => walk(),
        }?;
        // More nodes than widgets: one of them may have been the node of a
        // widget that is gone, whose box would stay.
        let known = children.len() >= self.engine.layout_children(node).len();
        (known || shared || self.engine.still_contents > 0).then_some(())
    }
}

/// Brings `boxes`, collected by the last layout, to where the widgets are
/// now. `None` when they must be collected again (then `boxes` may hold
/// anything).
pub(super) fn move_boxes(
    root: &dyn Widget,
    node: NodeId,
    engine: &mut LayoutEngine,
    boxes: &mut LayoutBoxes,
    last: Collected,
) -> Option<Collected> {
    let mut next = Collected::new(root.id(), node, engine);
    if engine.still_contents == 0 && engine.subtrees_handed_back() == 0
        || last.moves >= MOVES
        || (last.root, last.node, last.nodes) != (next.root, next.node, next.nodes)
    {
        return None;
    }
    let Collected {
        run,
        contents,
        moves,
        mut exact,
        ..
    } = last;
    exact.clear();
    next.exact = exact;
    let mut walk = Move {
        engine,
        run,
        boxes,
        last: &contents,
        next,
        by: None,
        moved: Vec::new(),
        still: Vec::new(),
    };
    let origin = Point { x: 0.0, y: 0.0 };
    walk.walk(
        Still {
            widget: root,
            node,
            origin,
        },
        false,
        false,
    )?;
    let still = std::mem::take(&mut walk.still);
    let by = walk.by;
    if by.is_some() {
        // The whole map moves, so what stayed is looked at after all.
        for at in still {
            walk.walk(at, false, false)?;
        }
    } else {
        walk.moved.extend(still.iter().map(|at| at.widget.id()));
    }
    let Move {
        mut next, moved, ..
    } = walk;
    if let Some((x, y)) = by {
        for rect in boxes.values_mut() {
            rect.x += x;
            rect.y += y;
        }
        next.moves = moves + 1;
    } else {
        next.moves = moves;
    }
    for &(id, rect) in &next.exact {
        boxes.insert(id, rect);
    }
    MOVED.with(|m| m.borrow_mut().extend(moved));
    Some(next)
}
