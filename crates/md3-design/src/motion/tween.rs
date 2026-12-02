//! A value animated from one state to another, advanced by an explicit clock.

use super::ease::Ease;
use super::interpolate::Interpolate;
use super::playhead::{
    fire, seconds, AnimationDone, AnimationEnd, EndWaiters, Events, Playhead, ReducedMotion, Repeat,
};
use super::timeline::{global_time_scale, root_step, TimelineDefaults};
use std::fmt;

/// Duration, in seconds, of a tween that does not name one.
pub const DEFAULT_TWEEN_DURATION: f32 = 0.3;

type Refresh<T> = Box<dyn FnMut(&T) -> T>;
type OnUpdate<T> = Box<dyn FnMut(&T)>;

enum Path<T> {
    Between { start: T, end: T },
    Sampled(Box<dyn Fn(f32) -> T>),
}

/// A value going from one state to another.
///
/// Nothing runs by itself: call [`tick`](Self::tick) once per frame with the
/// elapsed seconds. It returns `false` once there is nothing left to do, so
/// the host can stop asking for frames.
///
/// ```
/// use md3_design::motion::{Ease, Tween};
///
/// let mut tween = Tween::to(0.0f32, 100.0).with_duration(1.0).with_ease(Ease::linear());
/// assert!(tween.tick(0.5));
/// assert_eq!(*tween.value(), 50.0);
/// assert!(!tween.tick(0.5));
/// ```
pub struct Tween<T: Interpolate> {
    path: Path<T>,
    value: T,
    revert_to: T,
    head: Playhead,
    duration: Option<f64>,
    ease: Option<Ease>,
    repeat: Option<Repeat>,
    repeat_delay: Option<f64>,
    yoyo: Option<bool>,
    delay: Option<f64>,
    refresh: Option<Refresh<T>>,
    /// The start and end from before the first repeat refresh rewrote them;
    /// [`restart`](Self::restart) plays these again.
    original: Option<(T, T)>,
    /// A timeline above plays the short fade of reduced motion: the curve is
    /// dropped and the timing kept (the timeline compresses the clock).
    linear_for_parent: bool,
    events: Events,
    on_update: Option<OnUpdate<T>>,
    target: Option<OnUpdate<T>>,
    waiters: EndWaiters,
    /// A tween without length is either before or after its single instant.
    instant_done: bool,
    completed: bool,
}

impl<T: Interpolate + fmt::Debug> fmt::Debug for Tween<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tween")
            .field("value", &self.value)
            .field("head", &self.head)
            .finish_non_exhaustive()
    }
}

impl<T: Interpolate> Tween<T> {
    fn new(path: Path<T>, value: T, revert_to: T) -> Self {
        let mut tween = Self {
            path,
            value,
            revert_to,
            head: Playhead::default(),
            duration: None,
            ease: None,
            repeat: None,
            repeat_delay: None,
            yoyo: None,
            delay: None,
            refresh: None,
            original: None,
            linear_for_parent: false,
            events: Events::default(),
            on_update: None,
            target: None,
            waiters: EndWaiters::default(),
            instant_done: false,
            completed: false,
        };
        tween.resolve_timing();
        tween
    }

    /// From `current`, the value the target has now, to `end`.
    pub fn to(current: T, end: T) -> Self {
        Self::new(
            Path::Between {
                start: current.clone(),
                end,
            },
            current.clone(),
            current,
        )
    }

    /// From `start` to `current`, the value the target has now. The tween
    /// shows `start` right away; [`revert`](Self::revert) restores `current`.
    pub fn from(start: T, current: T) -> Self {
        Self::new(
            Path::Between {
                start: start.clone(),
                end: current.clone(),
            },
            start,
            current,
        )
    }

    /// From `start` to `end`. The tween shows `start` right away.
    pub fn from_to(start: T, end: T) -> Self {
        Self::new(
            Path::Between {
                start: start.clone(),
                end,
            },
            start.clone(),
            start,
        )
    }

    /// Applies `value` on the first tick, after any delay.
    /// [`revert`](Self::revert) restores `current`.
    pub fn set(current: T, value: T) -> Self {
        Self::to(current, value).with_duration(0.0)
    }

    /// A tween along any function of progress, such as
    /// [`Keyframes`](super::Keyframes). Linear unless given a curve.
    pub fn sampled(sampler: impl Fn(f32) -> T + 'static) -> Self {
        let first = sampler(0.0);
        let mut tween = Self::new(Path::Sampled(Box::new(sampler)), first.clone(), first);
        tween.ease = Some(Ease::linear());
        tween
    }

    /// Seconds of one iteration. Without it, the timeline's defaults or
    /// [`DEFAULT_TWEEN_DURATION`] apply.
    #[must_use]
    pub fn with_duration(mut self, seconds_long: f32) -> Self {
        self.duration = Some(seconds(seconds_long));
        self.resolve_timing();
        self
    }

    /// Seconds to wait before starting.
    #[must_use]
    pub fn with_delay(mut self, delay: f32) -> Self {
        self.delay = Some(seconds(delay));
        self.resolve_timing();
        self
    }

    /// How many more times to play, as a count or [`Repeat::Forever`].
    #[must_use]
    pub fn with_repeat(mut self, repeat: impl Into<Repeat>) -> Self {
        self.repeat = Some(repeat.into());
        self.resolve_timing();
        self
    }

    /// Seconds to hold between iterations.
    #[must_use]
    pub fn with_repeat_delay(mut self, delay: f32) -> Self {
        self.repeat_delay = Some(seconds(delay));
        self.resolve_timing();
        self
    }

    /// Plays every other iteration backwards.
    #[must_use]
    pub fn with_yoyo(mut self, yoyo: bool) -> Self {
        self.yoyo = Some(yoyo);
        self.resolve_timing();
        self
    }

    /// The curve. Without it, the timeline's defaults or the Material 3
    /// emphasized curve apply.
    #[must_use]
    pub fn with_ease(mut self, ease: Ease) -> Self {
        self.ease = Some(ease);
        self
    }

    /// Recomputes the tween on each new forward iteration: `next_end` gets the
    /// value the iteration starts from and returns where it should go.
    #[must_use]
    pub fn with_repeat_refresh(mut self, next_end: impl FnMut(&T) -> T + 'static) -> Self {
        self.refresh = Some(Box::new(next_end));
        self
    }

    /// Multiplies the speed; 2 plays twice as fast. Negative values are ignored.
    #[must_use]
    pub fn with_time_scale(mut self, scale: f32) -> Self {
        self.set_time_scale(scale);
        self
    }

    /// Starts paused, waiting for [`play`](Self::play).
    #[must_use]
    pub fn with_paused(mut self, paused: bool) -> Self {
        self.head.paused = paused;
        self
    }

    /// Whether the user asked for reduced motion.
    #[must_use]
    pub fn with_reduced_motion(mut self, reduced: bool) -> Self {
        self.set_reduced_motion(reduced);
        self
    }

    /// What to do under reduced motion; a short fade by default.
    #[must_use]
    pub fn with_reduced_motion_policy(mut self, policy: ReducedMotion) -> Self {
        self.head.reduced_policy = policy;
        if self.head.reduced.is_some() {
            self.head.reduced = Some(policy);
        }
        self
    }

    /// Where the value goes: `sink` receives the current value now and every
    /// new value after that, also on a seek or a revert, which callbacks skip.
    /// A tween inside a [`Timeline`](super::Timeline) is read through this.
    #[must_use]
    pub fn with_target(mut self, mut sink: impl FnMut(&T) + 'static) -> Self {
        sink(&self.value);
        self.target = Some(Box::new(sink));
        self
    }

    /// The value [`revert`](Self::revert) restores, when it is not the one
    /// the tween starts from.
    #[must_use]
    pub fn with_revert_value(mut self, value: T) -> Self {
        self.revert_to = value;
        self
    }

    /// Called when the tween leaves its start.
    #[must_use]
    pub fn with_on_start(mut self, callback: impl FnMut() + 'static) -> Self {
        self.events.start = Some(Box::new(callback));
        self
    }

    /// Called on every frame that changes the value.
    #[must_use]
    pub fn with_on_update(mut self, callback: impl FnMut(&T) + 'static) -> Self {
        self.on_update = Some(Box::new(callback));
        self
    }

    /// Called when a new iteration begins.
    #[must_use]
    pub fn with_on_repeat(mut self, callback: impl FnMut() + 'static) -> Self {
        self.events.repeat = Some(Box::new(callback));
        self
    }

    /// Called when the tween reaches its end playing forward.
    #[must_use]
    pub fn with_on_complete(mut self, callback: impl FnMut() + 'static) -> Self {
        self.events.complete = Some(Box::new(callback));
        self
    }

    /// Called when the tween gets back to its start playing backwards.
    #[must_use]
    pub fn with_on_reverse_complete(mut self, callback: impl FnMut() + 'static) -> Self {
        self.events.reverse_complete = Some(Box::new(callback));
        self
    }

    pub(super) fn head(&self) -> &Playhead {
        &self.head
    }

    pub(super) fn fill_defaults(&mut self, defaults: &TimelineDefaults) {
        self.duration = self.duration.or(defaults.duration);
        self.delay = self.delay.or(defaults.delay);
        self.repeat = self.repeat.or(defaults.repeat);
        self.repeat_delay = self.repeat_delay.or(defaults.repeat_delay);
        self.yoyo = self.yoyo.or(defaults.yoyo);
        if self.ease.is_none() {
            self.ease.clone_from(&defaults.ease);
        }
        self.resolve_timing();
    }

    fn resolve_timing(&mut self) {
        self.head.duration = self
            .duration
            .unwrap_or_else(|| f64::from(DEFAULT_TWEEN_DURATION));
        self.head.repeat = self.repeat.unwrap_or_default();
        self.head.repeat_delay = self.repeat_delay.unwrap_or(0.0);
        self.head.yoyo = self.yoyo.unwrap_or(false);
        let delay = self.delay.unwrap_or(0.0);
        self.head.delay_left = (self.head.delay_left - self.head.delay + delay).max(0.0);
        self.head.delay = delay;
    }

    /// Advances by `dt` seconds and returns whether more frames are needed.
    /// A `dt` that is not finite or is negative does not advance the clock.
    pub fn tick(&mut self, dt: f32) -> bool {
        if !self.is_active() {
            return false;
        }
        if global_time_scale() <= 0.0 {
            return false;
        }
        if let Some(target) = self.head.advance(root_step(dt)) {
            let target = if self.head.reversed && target <= 0.0 {
                -1.0
            } else {
                target
            };
            self.render(target, true);
        }
        self.is_active()
    }

    /// Whether [`tick`](Self::tick) still has something to do.
    pub fn is_active(&self) -> bool {
        let done = if self.head.total() <= 0.0 {
            self.instant_done != self.head.reversed
        } else {
            self.head.at_end()
        };
        !self.head.killed && !self.head.paused && self.head.time_scale > 0.0 && !done
    }

    /// Current value.
    pub fn value(&self) -> &T {
        &self.value
    }

    /// Seconds of every iteration and pause together, without the delay.
    /// Infinite when repeating forever.
    pub fn total_duration(&self) -> f32 {
        self.head.total() as f32
    }

    /// Progress of the current iteration, from 0 to 1.
    pub fn progress(&self) -> f32 {
        self.head.progress()
    }

    /// Progress over every iteration, from 0 to 1.
    pub fn total_progress(&self) -> f32 {
        self.head.total_progress()
    }

    /// Plays forward from where it is.
    pub fn play(&mut self) {
        self.head.paused = false;
        self.head.reversed = false;
    }

    /// Stops the clock where it is.
    pub fn pause(&mut self) {
        self.head.paused = true;
    }

    /// Plays backwards from where it is.
    pub fn reverse(&mut self) {
        self.head.paused = false;
        self.head.reversed = true;
    }

    /// Whether the tween is paused.
    pub fn is_paused(&self) -> bool {
        self.head.paused
    }

    /// Whether the tween is playing backwards.
    pub fn is_reversed(&self) -> bool {
        self.head.reversed
    }

    /// Goes back to the start, without the delay, and plays forward. A path
    /// rewritten by [`with_repeat_refresh`](Self::with_repeat_refresh) goes
    /// back to the one the tween was built with.
    pub fn restart(&mut self) {
        let restored = self.restore_original_path();
        if restored && self.head.total() > 0.0 && self.head.total_time == 0.0 {
            // Already at the start: `render` would keep the refreshed value.
            self.value = self.sample(0.0);
            self.emit_target();
        }
        self.render(-1.0, false);
        self.completed = false;
        self.head.delay_left = 0.0;
        self.play();
    }

    /// Jumps to `time`, in seconds over all iterations, without firing the
    /// callbacks of what was skipped.
    pub fn seek(&mut self, time: f32) {
        self.head.delay_left = 0.0;
        self.render(seconds(time), false);
    }

    /// Like [`seek`](Self::seek), firing the callbacks of the place it lands on.
    pub fn seek_with_events(&mut self, time: f32) {
        self.head.delay_left = 0.0;
        self.render(seconds(time), true);
    }

    /// Jumps within the current iteration, without callbacks.
    pub fn set_progress(&mut self, progress: f32) {
        self.head.delay_left = 0.0;
        let time = self.head.time_of_progress(progress);
        self.render(time, false);
    }

    /// Multiplies the speed; 2 plays twice as fast. Negative values are ignored.
    pub fn set_time_scale(&mut self, scale: f32) {
        if scale.is_finite() && scale >= 0.0 {
            self.head.time_scale = f64::from(scale);
        }
    }

    /// Whether the user asked for reduced motion, from now on.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.head.reduced = reduced.then_some(self.head.reduced_policy);
    }

    /// Stops for good, leaving the value where it is. No more callbacks.
    pub fn kill(&mut self) {
        self.head.killed = true;
        self.waiters.finish(AnimationEnd::Killed);
    }

    /// Stops for good and restores the value from before the tween.
    pub fn revert(&mut self) {
        self.kill();
        self.value = self.revert_to.clone();
        self.emit_target();
    }

    /// A future for the end of the tween; see [`AnimationEnd`]. It resolves
    /// once, when the tween first reaches its end playing forward.
    pub fn then(&mut self) -> AnimationDone {
        let already = if self.head.killed {
            Some(AnimationEnd::Killed)
        } else {
            self.completed.then_some(AnimationEnd::Completed)
        };
        self.waiters.wait(already)
    }

    /// Under the short fade of a timeline above it, the tween runs linearly;
    /// its length, repeats and delay stay as placed.
    pub(super) fn set_linear_for_parent(&mut self, linear: bool) {
        self.linear_for_parent = linear;
    }

    fn sample(&self, progress: f32) -> T {
        let linear;
        let ease = if self.head.reduced == Some(ReducedMotion::ShortFade) || self.linear_for_parent
        {
            linear = Ease::linear();
            &linear
        } else {
            match &self.ease {
                Some(ease) => ease,
                None => {
                    linear = Ease::default();
                    &linear
                }
            }
        };
        let ratio = ease.sample(progress);
        match &self.path {
            Path::Between { start, end } => {
                if ratio == 0.0 {
                    start.clone()
                } else if ratio == 1.0 {
                    end.clone()
                } else {
                    start.interpolate(end, ratio)
                }
            }
            Path::Sampled(sampler) => sampler(ratio),
        }
    }

    fn refresh_path(&mut self) {
        let Some(next_end) = self.refresh.as_mut() else {
            return;
        };
        if let Path::Between { start, end } = &mut self.path {
            if self.original.is_none() {
                self.original = Some((start.clone(), end.clone()));
            }
            // A yoyo comes back to its start; otherwise the end is where it is.
            let base = if self.head.yoyo {
                start.clone()
            } else {
                end.clone()
            };
            *end = next_end(&base);
            *start = base;
        }
    }

    /// Undoes every repeat refresh; `true` when there was one.
    fn restore_original_path(&mut self) -> bool {
        let Some((first_start, first_end)) = self.original.take() else {
            return false;
        };
        if let Path::Between { start, end } = &mut self.path {
            *start = first_start;
            *end = first_end;
        }
        true
    }

    fn emit_target(&mut self) {
        if let Some(sink) = self.target.as_mut() {
            sink(&self.value);
        }
    }

    fn notify_update(&mut self, events: bool) {
        if events {
            if let Some(callback) = self.on_update.as_mut() {
                callback(&self.value);
            }
        }
    }

    fn reach_end(&mut self, events: bool) {
        if events {
            fire(&mut self.events.complete);
        }
        if !self.completed {
            self.completed = true;
            self.waiters.finish(AnimationEnd::Completed);
        }
    }

    fn render_instant(&mut self, time: f64, events: bool) {
        let after = time >= 0.0;
        if after == self.instant_done {
            return;
        }
        self.instant_done = after;
        self.value = self.sample(if after { 1.0 } else { 0.0 });
        self.emit_target();
        if after {
            if events {
                fire(&mut self.events.start);
            }
            self.notify_update(events);
            self.reach_end(events);
        } else {
            self.notify_update(events);
            if events {
                fire(&mut self.events.reverse_complete);
            }
        }
    }

    /// Shows `time` (seconds over all iterations; negative means before the
    /// start). Skipped callbacks never fire; `events` says whether those of
    /// the crossing into `time` do.
    pub(super) fn render(&mut self, time: f64, events: bool) {
        if self.head.killed {
            return;
        }
        let total = self.head.total();
        if total <= 0.0 {
            self.render_instant(time, events);
            return;
        }
        let previous = self.head.total_time;
        let time = time.clamp(0.0, total);
        if time == previous {
            return;
        }
        let before = self.head.locate(previous);
        let place = self.head.locate(time);
        self.head.total_time = time;
        let forward = time > previous;
        let crossed = place.iteration != before.iteration;
        if crossed && forward && (!self.head.yoyo || place.iteration % 2.0 == 0.0) {
            self.refresh_path();
        }
        self.value = self.sample((place.local / self.head.duration) as f32);
        self.emit_target();
        if events && previous == 0.0 && time > 0.0 {
            fire(&mut self.events.start);
        }
        self.notify_update(events);
        if events && crossed {
            fire(&mut self.events.repeat);
        }
        if time >= total {
            self.reach_end(events);
        } else if time <= 0.0 && previous > 0.0 && events {
            fire(&mut self.events.reverse_complete);
        }
    }
}
