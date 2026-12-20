//! Bars that make room while the content goes down.
use super::ScrollState;
use crate::core::animation::SpringTrack;
use crate::core::dirty::{Dirty, DirtyFlags};
use md3_design::motion::SpringPreset;
use md3_design::MotionTokens;
use std::cell::Cell;
use std::rc::Rc;

/// How far the content goes down before the bar shrinks, dp.
const DOWN: f32 = 24.0;
/// How far it goes back up before the bar returns, dp.
const UP: f32 = 12.0;
/// Content that scrolls less than this never shrinks the bar, dp: the room
/// it gives back could be all there is to scroll.
const LEAST_CONTENT: f32 = 160.0;

/// What the scroll says about the bar.
#[derive(Debug, Default)]
struct Direction {
    minimized: Cell<bool>,
    last: Cell<f32>,
    /// How far the content went in its current direction: down is positive.
    run: Cell<f32>,
}

impl Direction {
    fn moved_to(&self, offset: f32, end: f32) {
        // Past an end (a bounce) the content stands still.
        let offset = offset.clamp(0.0, end.max(0.0));
        let moved = offset - self.last.replace(offset);
        if offset <= 0.0 || end < LEAST_CONTENT {
            self.run.set(0.0);
            self.minimized.set(false);
            return;
        }
        // A view that got taller is moved up to its new end: nobody scrolled.
        if moved < 0.0 && offset >= end {
            return;
        }
        let run = self.run.get();
        let run = if run * moved < 0.0 {
            moved
        } else {
            run + moved
        };
        self.run.set(run);
        if run >= DOWN {
            self.minimized.set(true);
        } else if run <= -UP {
            self.minimized.set(false);
        }
    }
}

/// How small a bar is while the content of a [`ScrollState`] scrolls: it
/// shrinks on the way down and returns on the way up and at the top.
///
/// The bar owns one, takes [`value`](Self::value) (0 full, 1 small) in its
/// layout and calls [`tick`](Self::tick). A resting view costs nothing.
pub struct ScrollMinimize {
    direction: Rc<Direction>,
    way: SpringTrack,
    reduced_motion: bool,
    /// Keeps the registration in the scroll state.
    _observer: Rc<dyn Fn()>,
}

impl std::fmt::Debug for ScrollMinimize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScrollMinimize")
            .field("direction", &self.direction)
            .field("value", &self.value())
            .finish_non_exhaustive()
    }
}

impl ScrollMinimize {
    /// Follows `state`; `flags` are those of the bar, marked for a tick when
    /// it is to change.
    pub fn new(state: &ScrollState, flags: &DirtyFlags) -> Self {
        let direction = Rc::<Direction>::default();
        direction.last.set(state.offset());
        let (seen, view, flags) = (direction.clone(), state.clone(), flags.clone());
        let observer: Rc<dyn Fn()> = Rc::new(move || {
            let before = seen.minimized.get();
            seen.moved_to(view.offset(), view.max_offset().1);
            if seen.minimized.get() != before {
                flags.mark(Dirty::TICK);
            }
        });
        state.observe(&observer);
        Self {
            direction,
            way: SpringTrack::new(0.0, SpringPreset::DefaultSpatial),
            reduced_motion: false,
            _observer: observer,
        }
    }

    /// The bar is small, or on its way there.
    pub fn is_minimized(&self) -> bool {
        self.direction.minimized.get()
    }

    /// Brings the bar back until the content goes down again.
    pub fn restore(&self) {
        self.direction.run.set(0.0);
        self.direction.minimized.set(false);
    }

    /// From 0, full, to 1, small.
    pub fn value(&self) -> f32 {
        self.way.value().clamp(0.0, 1.0)
    }

    fn target(&self) -> f32 {
        f32::from(u8::from(self.is_minimized()))
    }

    /// Nothing to do until the content scrolls.
    pub fn is_idle(&self) -> bool {
        !self.way.is_active() && self.way.value() == self.target()
    }

    /// Takes the spring of the theme.
    pub fn set_motion(&mut self, motion: &MotionTokens) {
        self.way.set_motion(motion);
    }

    /// Changes size at once.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
    }

    /// Moves `dt` seconds ahead; `true` when the size changed.
    pub fn tick(&mut self, dt: f32) -> bool {
        if self.is_idle() {
            return false;
        }
        let before = self.value();
        if self.reduced_motion {
            self.way.snap_to(self.target());
        } else {
            self.way.set_target(self.target());
            self.way.tick(dt);
        }
        self.value() != before || self.way.is_active()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(content: f32) -> (ScrollState, ScrollMinimize, DirtyFlags) {
        let (state, flags) = (ScrollState::new(), DirtyFlags::new());
        state.store_extents((300.0, 500.0), (300.0, content));
        let bar = ScrollMinimize::new(&state, &flags);
        (state, bar, flags)
    }

    fn settle(bar: &mut ScrollMinimize) {
        assert!((0..300).any(|_| !bar.tick(1.0 / 60.0)), "it settles");
        assert!(bar.is_idle());
    }

    #[test]
    fn shrinks_on_the_way_down_and_returns_on_the_way_up() {
        let (state, mut bar, flags) = bar(2000.0);
        flags.clear(Dirty::ALL);
        state.store(0.0, 10.0);
        assert!(bar.is_idle(), "a little is not a scroll");
        state.store(0.0, 40.0);
        assert!(flags.is_dirty(Dirty::TICK) && !bar.is_idle());
        bar.tick(1.0 / 60.0);
        assert!(bar.value() > 0.0 && bar.value() < 1.0, "by a spring");
        settle(&mut bar);
        assert_eq!(bar.value(), 1.0);

        state.store(0.0, 34.0);
        assert!(bar.is_minimized(), "a finger that trembles");
        state.store(0.0, 26.0);
        assert!(!bar.is_minimized());
        settle(&mut bar);
        assert_eq!(bar.value(), 0.0);
    }

    #[test]
    fn the_top_brings_it_back_and_a_bounce_does_not_count() {
        let (state, mut bar, _) = bar(2000.0);
        state.store(0.0, 30.0);
        assert!(bar.is_minimized());
        state.store(0.0, 0.0);
        assert!(!bar.is_minimized());
        // To the end, past it and back, and a view that grew.
        state.store(0.0, 1500.0);
        state.store(0.0, 1560.0);
        state.store(0.0, 1500.0);
        assert!(bar.is_minimized());
        state.store_extents((300.0, 540.0), (300.0, 2000.0));
        state.store(0.0, 1460.0);
        assert!(bar.is_minimized(), "the room the bar gave back");
        bar.set_reduced_motion(true);
        assert!(bar.tick(0.0) && bar.value() == 1.0, "at once");
        bar.restore();
        settle(&mut bar);
        assert_eq!(bar.value(), 0.0);
    }

    #[test]
    fn short_content_never_shrinks_it() {
        let (state, bar, _) = bar(600.0);
        state.store(0.0, 100.0);
        assert!(!bar.is_minimized());
    }
}
