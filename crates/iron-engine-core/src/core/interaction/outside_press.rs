//! Outside-press watch: a non-modal surface hears a press outside its area
//! without covering the window.
//!
//! A tooltip-like surface (a persistent tooltip, a passive hint) must close
//! when the user presses elsewhere, but that press must still reach what is
//! under the pointer, and the surface must never take hover from the rest of
//! the page. A whole-window hit box cannot do both: the top hit box takes the
//! press and the hover. Modal surfaces (menus, dialogs, select popups) keep
//! their covering box, since swallowing the outside press is right for them.
//!
//! A widget calls [`watch_outside_press`] from
//! [`Widget::collect_overlay_hit_boxes`](crate::core::widget::Widget::collect_overlay_hit_boxes)
//! (or anywhere in the paint walk) each frame it wants the watch. The
//! registrations of a window are rebuilt by every paint walk of its root: one
//! the widget does not repeat is gone after the next walk, so a stale watch
//! cannot stay. A frame skipped whole (nothing changed) keeps the previous
//! walk's watches, like it keeps its hit boxes.
//!
//! On a press, [`InteractionManager`](super::InteractionManager) sends
//! [`DomEventKind::PointerDownOutside`] to every owner none of whose areas
//! holds the press, before the normal dispatch; their responses never stop
//! the press, which then goes to the widget under the pointer as usual.
//!
//! [`DomEventKind::PointerDownOutside`]: crate::js::events::DomEventKind::PointerDownOutside

use std::cell::RefCell;

use crate::core::widget::WidgetId;
use crate::layout::engine::LayoutRect;

/// One outside-press registration: `owner` hears a press outside `area`.
/// Several registrations of the same owner form one area (their union).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutsidePressWatch {
    /// Widget that receives `PointerDownOutside`.
    pub owner: WidgetId,
    /// Area, in window coordinates, where a press is not outside.
    pub area: LayoutRect,
}

/// Roots whose watches are kept (one per window; tests make more).
const MAX_ROOTS: usize = 32;

#[derive(Default)]
struct Registry {
    /// Walks in progress (a nested walk of another root stacks).
    building: Vec<(WidgetId, Vec<OutsidePressWatch>)>,
    /// Watches of the last finished walk of each root.
    frames: Vec<(WidgetId, Vec<OutsidePressWatch>)>,
}

iron_thread_store::thread_store! {
    static REGISTRY: RefCell<Registry> = RefCell::new(Registry::default());
}

/// Asks to hear a press outside `area` in the current paint walk: `owner`
/// receives `DomEventKind::PointerDownOutside` when a press lands outside
/// every area it registered, before the press is dispatched normally. Call it
/// each frame the watch is wanted; outside a paint walk it does nothing.
pub fn watch_outside_press(owner: WidgetId, area: LayoutRect) {
    REGISTRY.with(|r| {
        if let Some((_, watches)) = r.borrow_mut().building.last_mut() {
            watches.push(OutsidePressWatch { owner, area });
        }
    });
}

/// The watches the last paint walk of `root` registered.
pub fn outside_press_watches(root: WidgetId) -> Vec<OutsidePressWatch> {
    REGISTRY.with(|r| {
        r.borrow()
            .frames
            .iter()
            .find(|(id, _)| *id == root)
            .map(|(_, w)| w.clone())
            .unwrap_or_default()
    })
}

/// Starts collecting the watches of a paint walk of `root`.
pub(crate) fn begin_walk(root: WidgetId) {
    REGISTRY.with(|r| r.borrow_mut().building.push((root, Vec::new())));
}

/// Ends the walk started last: its watches replace the root's previous ones.
pub(crate) fn end_walk() {
    REGISTRY.with(|r| {
        let mut r = r.borrow_mut();
        let Some((root, watches)) = r.building.pop() else {
            return;
        };
        r.frames.retain(|(id, _)| *id != root);
        if r.frames.len() >= MAX_ROOTS {
            r.frames.remove(0);
        }
        r.frames.push((root, watches));
    });
}

/// Drops the watches of `root` (a walk that produced no frame).
pub(crate) fn clear_root(root: WidgetId) {
    REGISTRY.with(|r| r.borrow_mut().frames.retain(|(id, _)| *id != root));
}

/// How many watches the current walk holds (to tell whether a subtree
/// registered any, which keeps it from being copied from the paint cache).
pub(crate) fn walk_len() -> usize {
    REGISTRY.with(|r| r.borrow().building.last().map_or(0, |(_, w)| w.len()))
}

/// Maps the watches registered since `start` through a paint transform
/// (their bounds in window coordinates).
pub(crate) fn transform_since(start: usize, matrix: crate::scene::Affine2) {
    REGISTRY.with(|r| {
        if let Some((_, watches)) = r.borrow_mut().building.last_mut() {
            for watch in watches.iter_mut().skip(start) {
                watch.area = if matrix.inverse().is_some() {
                    matrix.bounds(watch.area)
                } else {
                    LayoutRect::default()
                };
            }
        }
    });
}

/// Owners that must hear a press at `(x, y)` in the window of `root`: those
/// none of whose areas holds it, each once, in registration order.
pub(crate) fn owners_outside(root: WidgetId, x: f32, y: f32) -> Vec<(WidgetId, LayoutRect)> {
    REGISTRY.with(|r| {
        let r = r.borrow();
        let Some((_, watches)) = r.frames.iter().find(|(id, _)| *id == root) else {
            return Vec::new();
        };
        let mut out: Vec<(WidgetId, LayoutRect)> = Vec::new();
        for w in watches {
            if out.iter().any(|(id, _)| *id == w.owner) {
                continue;
            }
            let inside = watches
                .iter()
                .any(|o| o.owner == w.owner && o.area.contains_point(x, y));
            if !inside {
                out.push((w.owner, w.area));
            }
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::coords::LogicalPoint;
    use crate::core::interaction::{InteractionManager, WidgetHitBox};
    use crate::core::widget::{EventResponse, Widget};
    use crate::js::events::{DomEvent, DomEventKind};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    type Log = Rc<RefCell<Vec<(WidgetId, &'static str)>>>;

    /// A root that records which id each event was sent to.
    struct Recorder {
        id: WidgetId,
        log: Log,
    }
    impl std::fmt::Debug for Recorder {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "Recorder")
        }
    }
    impl Widget for Recorder {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn layout(
            &mut self,
            _: &mut crate::layout::engine::LayoutEngine,
            _: &crate::css::values::CssContext,
        ) -> crate::layout::NodeId {
            crate::layout::NodeId::PLACEHOLDER
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &crate::core::theme::ThemeManager,
            _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
        ) {
        }
        fn dispatch_event_to_target(
            &mut self,
            target: WidgetId,
            event: &DomEvent,
            _: LayoutRect,
        ) -> EventResponse {
            let kind = match event.kind {
                DomEventKind::PointerDownOutside { .. } => "outside",
                DomEventKind::PointerDown { .. } => "down",
                _ => return EventResponse::Ignored,
            };
            self.log.borrow_mut().push((target, kind));
            // A watcher that tries to consume must not stop the press.
            EventResponse::Consumed
        }
    }

    fn press(
        root: &mut Box<dyn Widget>,
        hits: &[WidgetHitBox],
        boxes: &HashMap<WidgetId, LayoutRect>,
        at: LogicalPoint,
    ) {
        let mut mgr = InteractionManager::new();
        mgr.on_pointer_down(at, 0, hits, root, boxes);
        mgr.on_pointer_up(at, 0, hits, root, boxes);
    }

    /// A watcher whose area does not hold the press hears it first; one
    /// whose area holds it does not; the press then reaches the widget under
    /// the pointer whatever the watchers answered. A walk that does not
    /// register a watch again drops it.
    #[test]
    fn a_press_outside_reaches_the_watchers_first_and_the_target_after() {
        let (root_id, target, far, near) = (
            WidgetId::next(),
            WidgetId::next(),
            WidgetId::next(),
            WidgetId::next(),
        );
        let log: Log = Rc::default();
        let mut root: Box<dyn Widget> = Box::new(Recorder {
            id: root_id,
            log: log.clone(),
        });
        let button = LayoutRect::new(200.0, 0.0, 100.0, 100.0);
        let hits = vec![WidgetHitBox {
            geometry: None,
            id: target,
            rect: button,
            clip: LayoutRect::new(0.0, 0.0, 400.0, 400.0),
            z_layer: 0,
            is_focusable: false,
        }];
        let boxes = HashMap::from([(target, button)]);
        let at = LogicalPoint::new(250.0, 50.0);

        // Frame 1: `far` watches a corner away from the press; `near`
        // watches two areas, one of which holds the press.
        begin_walk(root_id);
        watch_outside_press(far, LayoutRect::new(0.0, 0.0, 50.0, 50.0));
        watch_outside_press(near, LayoutRect::new(0.0, 300.0, 50.0, 50.0));
        watch_outside_press(near, LayoutRect::new(240.0, 40.0, 20.0, 20.0));
        end_walk();
        assert_eq!(outside_press_watches(root_id).len(), 3);
        press(&mut root, &hits, &boxes, at);
        assert_eq!(
            log.borrow().as_slice(),
            [(far, "outside"), (target, "down")],
            "the outside watcher first, never the one holding the press, then the target"
        );

        // Frame 2: nothing registers again: the watches are gone.
        log.borrow_mut().clear();
        begin_walk(root_id);
        end_walk();
        assert!(outside_press_watches(root_id).is_empty());
        press(&mut root, &hits, &boxes, at);
        assert_eq!(log.borrow().as_slice(), [(target, "down")]);

        // Frame 3: registered again, heard again.
        log.borrow_mut().clear();
        begin_walk(root_id);
        watch_outside_press(far, LayoutRect::new(0.0, 0.0, 50.0, 50.0));
        end_walk();
        press(&mut root, &hits, &boxes, at);
        assert_eq!(
            log.borrow().as_slice(),
            [(far, "outside"), (target, "down")]
        );

        // Another root's walk leaves this root's watches alone; a watch made
        // outside any walk is not kept.
        begin_walk(WidgetId::next());
        end_walk();
        watch_outside_press(near, LayoutRect::new(0.0, 0.0, 1.0, 1.0));
        assert_eq!(outside_press_watches(root_id).len(), 1);
        clear_root(root_id);
        assert!(outside_press_watches(root_id).is_empty());
    }
}
