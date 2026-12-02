//! The clock model shared by [`Tween`](super::Tween) and
//! [`Timeline`](super::Timeline), and how the end of one is awaited.
//!
//! Time is kept in `f64` seconds so that thousands of `f32` frame steps do not
//! drift; the public API speaks `f32`.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

/// How often an animation plays again after the first time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    /// Plays once.
    #[default]
    Never,
    /// Plays this many extra times.
    Times(u32),
    /// Plays until stopped.
    Forever,
}

impl From<u32> for Repeat {
    fn from(times: u32) -> Self {
        if times == 0 {
            Self::Never
        } else {
            Self::Times(times)
        }
    }
}

impl Repeat {
    fn extra(self) -> f64 {
        match self {
            Self::Never => 0.0,
            Self::Times(times) => f64::from(times),
            Self::Forever => f64::INFINITY,
        }
    }
}

/// What an animation does when the user asked for reduced motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReducedMotion {
    /// Plays once, linearly, in at most [`REDUCED_MOTION_FADE`] seconds. Delay
    /// and repeats are dropped.
    #[default]
    ShortFade,
    /// Lands on the final state on the next tick.
    JumpToEnd,
}

/// Longest duration of the [`ReducedMotion::ShortFade`] policy, in seconds.
pub const REDUCED_MOTION_FADE: f32 = 0.15;

/// How an awaited animation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationEnd {
    /// It reached its end playing forward.
    Completed,
    /// It was killed or dropped before that.
    Killed,
}

#[derive(Debug, Default)]
struct EndSlot {
    outcome: Cell<Option<AnimationEnd>>,
    waker: RefCell<Option<Waker>>,
}

/// A future for the end of an animation.
#[derive(Debug)]
#[must_use = "a future does nothing until awaited"]
pub struct AnimationDone(Rc<EndSlot>);

impl Future for AnimationDone {
    type Output = AnimationEnd;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<AnimationEnd> {
        match self.0.outcome.get() {
            Some(outcome) => Poll::Ready(outcome),
            None => {
                *self.0.waker.borrow_mut() = Some(context.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// The pending futures of one animation; dropping it ends them as killed, so
/// no one is left waiting forever.
#[derive(Debug, Default)]
pub(super) struct EndWaiters(Vec<Rc<EndSlot>>);

impl EndWaiters {
    pub(super) fn wait(&mut self, already: Option<AnimationEnd>) -> AnimationDone {
        let slot = Rc::new(EndSlot::default());
        if already.is_some() {
            slot.outcome.set(already);
        } else {
            self.0.push(slot.clone());
        }
        AnimationDone(slot)
    }

    pub(super) fn finish(&mut self, outcome: AnimationEnd) {
        for slot in self.0.drain(..) {
            slot.outcome.set(Some(outcome));
            if let Some(waker) = slot.waker.borrow_mut().take() {
                waker.wake();
            }
        }
    }
}

impl Drop for EndWaiters {
    fn drop(&mut self) {
        self.finish(AnimationEnd::Killed);
    }
}

/// Callbacks that take no value.
#[derive(Default)]
pub(super) struct Events {
    pub(super) start: Option<Box<dyn FnMut()>>,
    pub(super) repeat: Option<Box<dyn FnMut()>>,
    pub(super) complete: Option<Box<dyn FnMut()>>,
    pub(super) reverse_complete: Option<Box<dyn FnMut()>>,
}

pub(super) fn fire(callback: &mut Option<Box<dyn FnMut()>>) {
    if let Some(callback) = callback {
        callback();
    }
}

/// Duration or similar: not finite or negative reads as zero.
pub(super) fn seconds(value: f32) -> f64 {
    if value.is_finite() {
        f64::from(value).max(0.0)
    } else {
        0.0
    }
}

/// Position within a run of an animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Place {
    pub(super) iteration: f64,
    /// Seconds into the iteration, already mirrored on yoyo iterations.
    pub(super) local: f64,
}

/// One animation's clock. `total_time` runs over every iteration and pause
/// between them, from 0 to [`Playhead::total`]; the initial delay is apart.
#[derive(Debug, Clone)]
pub(super) struct Playhead {
    pub(super) duration: f64,
    pub(super) repeat: Repeat,
    pub(super) repeat_delay: f64,
    pub(super) yoyo: bool,
    pub(super) delay: f64,
    pub(super) delay_left: f64,
    pub(super) total_time: f64,
    pub(super) time_scale: f64,
    pub(super) paused: bool,
    pub(super) reversed: bool,
    pub(super) killed: bool,
    pub(super) reduced: Option<ReducedMotion>,
    pub(super) reduced_policy: ReducedMotion,
}

impl Default for Playhead {
    fn default() -> Self {
        Self {
            duration: 0.0,
            repeat: Repeat::Never,
            repeat_delay: 0.0,
            yoyo: false,
            delay: 0.0,
            delay_left: 0.0,
            total_time: 0.0,
            time_scale: 1.0,
            paused: false,
            reversed: false,
            killed: false,
            reduced: None,
            reduced_policy: ReducedMotion::ShortFade,
        }
    }
}

impl Playhead {
    fn extra_iterations(&self) -> f64 {
        if self.reduced.is_some() {
            0.0
        } else {
            self.repeat.extra()
        }
    }

    fn cycle(&self) -> f64 {
        self.duration
            + if self.reduced.is_some() {
                0.0
            } else {
                self.repeat_delay
            }
    }

    pub(super) fn total(&self) -> f64 {
        let extra = self.extra_iterations();
        if self.duration <= 0.0 {
            return 0.0;
        }
        if extra.is_infinite() {
            return f64::INFINITY;
        }
        self.duration * (extra + 1.0) + self.cycle_gap() * extra
    }

    fn cycle_gap(&self) -> f64 {
        self.cycle() - self.duration
    }

    /// Where `total_time` falls: which iteration, and how far into it.
    pub(super) fn locate(&self, total_time: f64) -> Place {
        let extra = self.extra_iterations();
        let cycle = self.cycle();
        let (iteration, raw) = if cycle <= 0.0 {
            (0.0, 0.0)
        } else if total_time >= self.total() {
            (extra, self.duration)
        } else {
            let iteration = (total_time / cycle).floor().min(extra);
            (
                iteration,
                (total_time - iteration * cycle).min(self.duration),
            )
        };
        let mirrored = self.yoyo && iteration % 2.0 == 1.0;
        Place {
            iteration,
            local: if mirrored { self.duration - raw } else { raw },
        }
    }

    /// Iteration progress `0.0..=1.0`.
    pub(super) fn progress(&self) -> f32 {
        if self.duration <= 0.0 {
            return 1.0;
        }
        (self.locate(self.total_time).local / self.duration) as f32
    }

    /// Progress over every iteration; 0 for one that never ends.
    pub(super) fn total_progress(&self) -> f32 {
        let total = self.total();
        if total <= 0.0 {
            1.0
        } else if total.is_infinite() {
            0.0
        } else {
            (self.total_time / total) as f32
        }
    }

    /// The `total_time` that shows `progress` of the current iteration.
    pub(super) fn time_of_progress(&self, progress: f32) -> f64 {
        let progress = if progress.is_nan() {
            0.0
        } else {
            f64::from(progress.clamp(0.0, 1.0))
        };
        let place = self.locate(self.total_time);
        let mirrored = self.yoyo && place.iteration % 2.0 == 1.0;
        let inside = self.duration * if mirrored { 1.0 - progress } else { progress };
        place.iteration * self.cycle() + inside
    }

    /// Whether the animation has reached the end it is heading for.
    pub(super) fn at_end(&self) -> bool {
        if self.reversed {
            self.total_time <= 0.0
        } else {
            self.total_time >= self.total()
        }
    }

    /// How fast the reduced-motion fade runs.
    fn reduced_rate(&self) -> f64 {
        let fade = f64::from(REDUCED_MOTION_FADE);
        if self.duration > fade {
            self.duration / fade
        } else {
            1.0
        }
    }

    /// Moves the clock by `dt` seconds of the host. Returns the `total_time`
    /// to render, or `None` while the delay is still running.
    pub(super) fn advance(&mut self, dt: f64) -> Option<f64> {
        let mut step = dt * self.time_scale;
        match self.reduced {
            Some(ReducedMotion::JumpToEnd) => {
                self.delay_left = 0.0;
                return Some(if self.reversed { 0.0 } else { self.total() });
            }
            Some(ReducedMotion::ShortFade) => {
                self.delay_left = 0.0;
                step *= self.reduced_rate();
            }
            None => {}
        }
        if !self.reversed && self.delay_left > 0.0 {
            let used = step.min(self.delay_left);
            self.delay_left -= used;
            step -= used;
            if self.delay_left > 0.0 {
                return None;
            }
        }
        let target = if self.reversed {
            self.total_time - step
        } else {
            self.total_time + step
        };
        Some(target.clamp(0.0, self.total()))
    }
}
