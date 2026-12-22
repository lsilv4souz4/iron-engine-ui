//! # Paint-based visibility signal
//!
//! A single mechanism for "is this widget on screen?", used by whatever animates
//! (skeleton, loading and progress indicators) and by whatever mounts on demand
//! (`Md3Deferred`). Before, each widget kept a `Cell<bool>` written during
//! painting; that only worked when the host painted the widget with an empty
//! clip. A container that **skips** painting a child outside the viewport left
//! the old mark at `true`, and the animation ran forever (an idleness
//! violation).
//!
//! ## How it works
//!
//! [`render_widget_tree`](crate::core::widget::render_widget_tree) numbers each
//! paint pass that really walks the tree (per layout engine, that is, per
//! window). [`PaintVisibility::note`] records, during painting, whether the
//! rectangle intersects the clip and in which pass that happened.
//! [`PaintVisibility::is_visible`] is true only when the last paint was
//! visible **and** is the most recent pass of that engine. Thus:
//!
//! * painted with an empty clip (scrolled out) → invisible;
//! * not painted in a pass that happened (the parent skipped the child) → invisible;
//! * whole frame reused (no new pass) → the previous state holds;
//! * painted outside a pass (a test calling `render` directly) → visible.
//!
//! Whatever becomes invisible must stop requesting frames (`tick` returns `false`).
//! When it is painted visible again, `note` returns `true` and, if there is a
//! host wake-up ([`PaintVisibility::set_wakeup`]), calls it: the host runs
//! a `tick` and the widget resumes the animation (or mounts the content) without polling.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

iron_thread_store::thread_store! {
    /// (engine, pass) of the paint in progress, if any.
    static CURRENT: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
    /// Last pass of each engine (few engines: one per window).
    static LATEST: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

fn latest(engine: u64) -> Option<u64> {
    LATEST.with(|l| {
        l.borrow()
            .iter()
            .find(|(e, _)| *e == engine)
            .map(|(_, p)| *p)
    })
}

/// Starts a paint pass of engine `engine` (called by
/// `render_widget_tree` right before walking the tree).
pub fn begin_paint_pass(engine: u64) {
    let pass = LATEST.with(|l| {
        let mut l = l.borrow_mut();
        match l.iter_mut().find(|(e, _)| *e == engine) {
            Some(entry) => {
                entry.1 = entry.1.wrapping_add(1);
                entry.1
            }
            None => {
                // Few live engines (one per window); tests make one per frame.
                if l.len() >= 32 {
                    l.remove(0);
                }
                l.push((engine, 1));
                1
            }
        }
    });
    CURRENT.with(|c| c.set(Some((engine, pass))));
}

/// Ends the pass in progress.
pub fn end_paint_pass() {
    CURRENT.with(|c| c.set(None));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    /// Never painted.
    Never,
    /// Painted outside the clip.
    Hidden,
    /// Painted visible in the pass (engine, pass), or outside a pass.
    Visible(Option<(u64, u64)>),
}

/// Visibility of a widget, written during painting and read in `tick`.
pub struct PaintVisibility {
    seen: Cell<Seen>,
    /// Value of [`is_visible`](Self::is_visible) before the first paint.
    optimistic: bool,
    wakeup: RefCell<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl std::fmt::Debug for PaintVisibility {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaintVisibility")
            .field("seen", &self.seen.get())
            .field("visible", &self.is_visible())
            .finish()
    }
}

impl Clone for PaintVisibility {
    fn clone(&self) -> Self {
        Self {
            seen: Cell::new(self.seen.get()),
            optimistic: self.optimistic,
            wakeup: RefCell::new(self.wakeup.borrow().clone()),
        }
    }
}

impl Default for PaintVisibility {
    fn default() -> Self {
        Self::optimistic()
    }
}

impl PaintVisibility {
    /// Visible until the first paint says otherwise (animations: the
    /// first frame already animates).
    pub fn optimistic() -> Self {
        Self {
            seen: Cell::new(Seen::Never),
            optimistic: true,
            wakeup: RefCell::new(None),
        }
    }

    /// Invisible until painted inside the clip (on-demand mounting).
    pub fn pessimistic() -> Self {
        Self {
            optimistic: false,
            ..Self::optimistic()
        }
    }

    /// Host wake-up, called when the widget becomes visible again.
    pub fn set_wakeup(&self, wakeup: Arc<dyn Fn() + Send + Sync>) {
        *self.wakeup.borrow_mut() = Some(wakeup);
    }

    /// `true` when there is a wake-up: whatever becomes visible again requests its
    /// own frame and does not need an active `tick`.
    pub fn has_wakeup(&self) -> bool {
        self.wakeup.borrow().is_some()
    }

    /// Records the paint of `rect` under `clip`. Returns `true` when the widget
    /// went from invisible to visible (and then already called the wake-up).
    pub fn note(
        &self,
        rect: crate::layout::engine::LayoutRect,
        clip: crate::layout::engine::LayoutRect,
    ) -> bool {
        let area = clip.intersect(rect);
        let visible = area.width > 0.0 && area.height > 0.0;
        let current = CURRENT.with(Cell::get);
        // Visible before this pass: during a pass the latest number is already
        // the current one, so the previous pass counts as "still visible".
        let was = match (self.seen.get(), current) {
            (Seen::Visible(Some((e, p))), Some((ce, cp))) if e == ce => {
                p == cp || p.wrapping_add(1) == cp
            }
            _ => self.is_visible(),
        };
        self.seen.set(if visible {
            Seen::Visible(current)
        } else {
            Seen::Hidden
        });
        let became = visible && !was;
        if became {
            // Whoever rests while out of sight answers otherwise now.
            crate::core::dirty::note_change();
            let wakeup = self.wakeup.borrow().clone();
            if let Some(wakeup) = wakeup {
                wakeup();
            }
        }
        became
    }

    /// Visible in the most recent paint of its window.
    pub fn is_visible(&self) -> bool {
        match self.seen.get() {
            Seen::Never => self.optimistic,
            Seen::Hidden => false,
            Seen::Visible(None) => true,
            Seen::Visible(Some((engine, pass))) => latest(engine).is_none_or(|l| l == pass),
        }
    }

    /// Forgets what was seen (the widget returns to its initial state).
    pub fn reset(&self) {
        self.seen.set(Seen::Never);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::engine::LayoutRect;

    #[test]
    fn skipped_in_a_pass_is_hidden() {
        let v = PaintVisibility::optimistic();
        assert!(v.is_visible());
        let r = LayoutRect::new(0.0, 0.0, 10.0, 10.0);
        begin_paint_pass(9_999);
        v.note(r, r);
        end_paint_pass();
        assert!(v.is_visible());
        // A new pass that does not paint the widget.
        begin_paint_pass(9_999);
        end_paint_pass();
        assert!(!v.is_visible());
        begin_paint_pass(9_999);
        assert!(v.note(r, r), "it became visible again");
        end_paint_pass();
        assert!(v.is_visible());
        v.note(r, LayoutRect::new(50.0, 50.0, 5.0, 5.0));
        assert!(!v.is_visible());
    }

    #[test]
    fn pessimistic_waits_for_paint() {
        let v = PaintVisibility::pessimistic();
        assert!(!v.is_visible());
        let r = LayoutRect::new(0.0, 0.0, 10.0, 10.0);
        assert!(v.note(r, r));
        assert!(v.is_visible());
    }
}
