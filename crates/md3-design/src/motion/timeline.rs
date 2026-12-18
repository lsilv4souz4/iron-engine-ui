//! Sequences of animations on one clock, with positions, labels and nesting.

use super::ease::Ease;
use super::interpolate::Interpolate;
use super::playhead::{
    fire, seconds, AnimationDone, AnimationEnd, EndWaiters, Events, Playhead, ReducedMotion, Repeat,
};
use super::stagger::Stagger;
use super::tween::Tween;
use std::cell::Cell;
use std::fmt;

iron_thread_store::thread_store! {
    static GLOBAL_TIME_SCALE: Cell<f64> = const { Cell::new(1.0) };
}

/// Speed multiplier of every animation advanced on this thread.
pub fn global_time_scale() -> f32 {
    GLOBAL_TIME_SCALE.with(|scale| scale.get() as f32)
}

/// Changes the speed of every animation advanced on this thread: 0.5 is half
/// speed. At 0 nothing moves and `tick` returns `false`, so whoever sets it
/// back gets a frame only from what is registered for tools, such as a
/// `MotionScope`; an animation you tick yourself needs you to ask for one.
/// Negative or non-finite values are ignored.
pub fn set_global_time_scale(scale: f32) {
    if scale.is_finite() && scale >= 0.0 {
        let before = GLOBAL_TIME_SCALE.with(|global| global.replace(f64::from(scale)));
        if before <= 0.0 && scale > 0.0 {
            super::registry::wake_all_sources();
        }
    }
}

/// The frame step of a root animation, in its host's seconds.
pub(super) fn root_step(dt: f32) -> f64 {
    seconds(dt) * GLOBAL_TIME_SCALE.with(Cell::get)
}

/// Where a child goes in a [`Timeline`]. A plain `f32` is an absolute time.
#[derive(Debug, Clone, PartialEq)]
pub enum At {
    /// The very start of the timeline.
    Start,
    /// An absolute time, in seconds.
    Time(f32),
    /// The current end of the timeline.
    End,
    /// Together with the child added last.
    WithPrevious,
    /// Right after the child added last.
    AfterPrevious,
    /// A label; one that does not exist yet is created at the current end.
    Label(String),
    /// Another position shifted by some seconds, which may be negative.
    Offset(Box<At>, f32),
}

impl At {
    /// A label position.
    pub fn label(name: impl Into<String>) -> Self {
        Self::Label(name.into())
    }

    /// This position shifted by `seconds`, which may be negative.
    #[must_use]
    pub fn offset(self, seconds: f32) -> Self {
        Self::Offset(Box::new(self), seconds)
    }
}

impl From<f32> for At {
    fn from(time: f32) -> Self {
        Self::Time(time)
    }
}

impl From<&str> for At {
    fn from(label: &str) -> Self {
        Self::label(label)
    }
}

/// A place to jump to: a time in seconds or a label.
#[derive(Debug, Clone, PartialEq)]
pub enum TimeTarget {
    /// A time in seconds, over all iterations.
    Time(f32),
    /// A label.
    Label(String),
}

impl From<f32> for TimeTarget {
    fn from(time: f32) -> Self {
        Self::Time(time)
    }
}

impl From<&str> for TimeTarget {
    fn from(label: &str) -> Self {
        Self::Label(label.to_owned())
    }
}

impl From<String> for TimeTarget {
    fn from(label: String) -> Self {
        Self::Label(label)
    }
}

/// What the children of a [`Timeline`] use for whatever they left unset.
#[derive(Debug, Clone, Default)]
pub struct TimelineDefaults {
    pub(super) duration: Option<f64>,
    pub(super) delay: Option<f64>,
    pub(super) ease: Option<Ease>,
    pub(super) repeat: Option<Repeat>,
    pub(super) repeat_delay: Option<f64>,
    pub(super) yoyo: Option<bool>,
}

impl TimelineDefaults {
    /// Seconds of one iteration.
    #[must_use]
    pub fn with_duration(mut self, duration: f32) -> Self {
        self.duration = Some(seconds(duration));
        self
    }

    /// Seconds to wait before each child.
    #[must_use]
    pub fn with_delay(mut self, delay: f32) -> Self {
        self.delay = Some(seconds(delay));
        self
    }

    /// The curve.
    #[must_use]
    pub fn with_ease(mut self, ease: Ease) -> Self {
        self.ease = Some(ease);
        self
    }

    /// How many more times to play.
    #[must_use]
    pub fn with_repeat(mut self, repeat: impl Into<Repeat>) -> Self {
        self.repeat = Some(repeat.into());
        self
    }

    /// Seconds to hold between iterations.
    #[must_use]
    pub fn with_repeat_delay(mut self, delay: f32) -> Self {
        self.repeat_delay = Some(seconds(delay));
        self
    }

    /// Plays every other iteration backwards.
    #[must_use]
    pub fn with_yoyo(mut self, yoyo: bool) -> Self {
        self.yoyo = Some(yoyo);
        self
    }
}

/// Something a [`Timeline`] can hold; [`Tween`] and [`Timeline`] itself.
pub trait Playable {
    /// Advances by `dt` host seconds, as a root; `false` when no more frames are needed.
    fn tick(&mut self, dt: f32) -> bool;
    /// Whether [`tick`](Self::tick) still has something to do.
    fn is_active(&self) -> bool;
    /// Seconds waited before it starts.
    fn delay(&self) -> f64;
    /// Seconds over all iterations, without the delay, at speed 1.
    fn total_seconds(&self) -> f64;
    /// Its own speed multiplier.
    fn speed(&self) -> f64;
    /// Whether its parent should leave it alone for now.
    fn is_held(&self) -> bool;
    /// Shows `time`, in its own seconds; negative means before its start.
    /// Skipped callbacks never fire; `events` says if the crossing's do.
    ///
    /// What it shows depends on `time` alone, and nothing changes before 0
    /// or from [`total_seconds`](Self::total_seconds) on: a timeline calls
    /// this while its playhead is around the child, once when it gets past
    /// either end, and not again until the playhead comes back.
    fn render_at(&mut self, time: f64, events: bool);
    /// Fills in what it left unset.
    fn apply_defaults(&mut self, defaults: &TimelineDefaults);
    /// Stops for good, leaving everything where it is.
    fn kill_all(&mut self);
    /// Stops for good and restores everything from before it started.
    fn revert_all(&mut self);
    /// Whether the user asked for reduced motion, from now on.
    fn apply_reduced_motion(&mut self, _reduced: bool) {}
    /// Whether a timeline holding it plays the short fade of reduced motion,
    /// from now on. The timeline compresses the clock; what it holds keeps
    /// its timing (length, repeats, delay) and only drops its curve, so the
    /// fade is linear all the way down.
    fn apply_parent_fade(&mut self, _fade: bool) {}
    /// What tools can read of it; `None` when its playhead is not its own.
    fn inspect(&self) -> Option<PlayableInspect> {
        None
    }
    /// Moves the playhead for a tool, without callbacks; `false` if it cannot.
    fn scrub_to(&mut self, _time: f32) -> bool {
        false
    }
    /// Pauses or plays for a tool; `false` if it cannot.
    fn set_held(&mut self, _held: bool) -> bool {
        false
    }
    /// Sets its speed for a tool; `false` if it cannot.
    fn set_speed(&mut self, _speed: f32) -> bool {
        false
    }
}

/// What a [`Playable`] shows to tools.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayableInspect {
    /// `"tween"`, `"timeline"`...
    pub kind: &'static str,
    /// Playhead over all iterations, in seconds.
    pub time: f32,
    /// Seconds over all iterations; one iteration when it repeats forever.
    pub duration: f32,
    /// Labels and their times.
    pub labels: Vec<(String, f32)>,
}

/// `total` unless it is infinite, then `one`.
fn finite_length(total: f64, one: f64) -> f32 {
    (if total.is_finite() { total } else { one }) as f32
}

impl<T: Interpolate + 'static> Playable for Tween<T> {
    fn inspect(&self) -> Option<PlayableInspect> {
        let head = self.head();
        Some(PlayableInspect {
            kind: "tween",
            time: head.total_time as f32,
            duration: finite_length(head.total(), head.duration),
            labels: Vec::new(),
        })
    }
    fn scrub_to(&mut self, time: f32) -> bool {
        self.seek(time);
        true
    }
    fn set_held(&mut self, held: bool) -> bool {
        if held {
            self.pause();
        } else if self.is_reversed() {
            self.reverse();
        } else {
            self.play();
        }
        true
    }
    fn set_speed(&mut self, speed: f32) -> bool {
        self.set_time_scale(speed);
        true
    }
    fn apply_reduced_motion(&mut self, reduced: bool) {
        self.set_reduced_motion(reduced);
    }
    fn apply_parent_fade(&mut self, fade: bool) {
        self.set_linear_for_parent(fade);
    }
    fn tick(&mut self, dt: f32) -> bool {
        Tween::tick(self, dt)
    }
    fn is_active(&self) -> bool {
        Tween::is_active(self)
    }
    fn delay(&self) -> f64 {
        self.head().delay
    }
    fn total_seconds(&self) -> f64 {
        self.head().total()
    }
    fn speed(&self) -> f64 {
        self.head().time_scale
    }
    fn is_held(&self) -> bool {
        self.head().paused
    }
    fn render_at(&mut self, time: f64, events: bool) {
        self.render(time, events);
    }
    fn apply_defaults(&mut self, defaults: &TimelineDefaults) {
        self.fill_defaults(defaults);
    }
    fn kill_all(&mut self) {
        self.kill();
    }
    fn revert_all(&mut self) {
        self.revert();
    }
}

struct CallbackChild(Box<dyn FnMut()>, bool);

impl Playable for CallbackChild {
    fn tick(&mut self, _dt: f32) -> bool {
        false
    }
    fn is_active(&self) -> bool {
        false
    }
    fn delay(&self) -> f64 {
        0.0
    }
    fn total_seconds(&self) -> f64 {
        0.0
    }
    fn speed(&self) -> f64 {
        1.0
    }
    fn is_held(&self) -> bool {
        false
    }
    fn render_at(&mut self, time: f64, events: bool) {
        let after = time >= 0.0;
        if after != self.1 {
            self.1 = after;
            if events {
                (self.0)();
            }
        }
    }
    fn apply_defaults(&mut self, _defaults: &TimelineDefaults) {}
    fn kill_all(&mut self) {}
    fn revert_all(&mut self) {}
}

struct Child {
    start: f64,
    speed: f64,
    held: bool,
    /// From this time of the timeline on, the child has been shown its end;
    /// see [`over_from`].
    over_from: f64,
    item: Box<dyn Playable>,
}

/// The first time of a timeline from which a child placed at `start`, playing
/// `total` seconds at `speed`, is over: every time `t` from it on has
/// `t > start` and `(t - start) * speed >= total`, in the very arithmetic the
/// timeline renders with, so a child rendered at such a time was shown its
/// end (and one that takes no time, its "after" side). Infinite when it never
/// is: it does not move, or it repeats forever.
fn over_from(start: f64, speed: f64, total: f64) -> f64 {
    if speed <= 0.0 || !total.is_finite() {
        return f64::INFINITY;
    }
    let mut time = start + total / speed;
    // The division and the sum round; a step or two up settles it.
    for _ in 0..8 {
        if time > start && (time - start) * speed >= total {
            return time;
        }
        time = time.next_up();
    }
    f64::INFINITY
}

struct PausePoint {
    time: f64,
    callback: Option<Box<dyn FnMut()>>,
}

struct Scrub {
    from: f64,
    to: f64,
    elapsed: f64,
    duration: f64,
    ease: Ease,
}

/// Animations placed on one clock.
///
/// ```
/// use md3_design::motion::{At, Ease, Timeline, Tween};
///
/// let fade = Tween::from_to(0.0f32, 1.0).with_duration(1.0).with_ease(Ease::linear());
/// let slide = Tween::from_to(0.0f32, 8.0).with_duration(1.0).with_ease(Ease::linear());
/// let mut timeline = Timeline::new()
///     .with(fade, At::End)
///     .with(slide, At::End.offset(-0.5)); // overlaps the last half second
/// assert_eq!(timeline.duration(), 1.5);
/// while timeline.tick(0.25) {}
/// ```
#[derive(Default)]
pub struct Timeline {
    head: Playhead,
    /// Sorted by start; children with the same start keep their order.
    children: Vec<Child>,
    /// For each child, the latest `over_from` of it and of those before it:
    /// it only grows, so the children that are all over at some time are a
    /// prefix found by a binary search.
    over_by: Vec<f64>,
    /// The next render visits every child: one was placed behind the playhead.
    visit_all: bool,
    /// Sorted by time.
    labels: Vec<(String, f64)>,
    pauses: Vec<PausePoint>,
    defaults: TimelineDefaults,
    last_start: f64,
    last_end: f64,
    /// Where the children were last rendered, within one iteration.
    local_time: f64,
    scrub: Option<Scrub>,
    /// A timeline above this one plays the short fade of reduced motion.
    parent_fade: bool,
    events: Events,
    on_update: Option<Box<dyn FnMut()>>,
    waiters: EndWaiters,
    instant_done: bool,
    completed: bool,
}

impl fmt::Debug for Timeline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Timeline")
            .field("head", &self.head)
            .field("children", &self.children.len())
            .field("labels", &self.labels)
            .finish_non_exhaustive()
    }
}

impl Timeline {
    /// An empty timeline.
    pub fn new() -> Self {
        Self::default()
    }

    /// [`add`](Self::add) for building a timeline in one expression.
    #[must_use]
    pub fn with(mut self, child: impl Playable + 'static, at: impl Into<At>) -> Self {
        self.add(child, at);
        self
    }

    /// What tweens added from now on use for whatever they left unset. A
    /// nested timeline keeps what it was built with: its children are placed.
    #[must_use]
    pub fn with_defaults(mut self, defaults: TimelineDefaults) -> Self {
        self.defaults = defaults;
        self
    }

    /// Seconds to wait before starting.
    #[must_use]
    pub fn with_delay(mut self, delay: f32) -> Self {
        self.head.delay = seconds(delay);
        self.head.delay_left = self.head.delay;
        self
    }

    /// How many more times to play the whole timeline.
    #[must_use]
    pub fn with_repeat(mut self, repeat: impl Into<Repeat>) -> Self {
        self.head.repeat = repeat.into();
        self
    }

    /// Seconds to hold between iterations.
    #[must_use]
    pub fn with_repeat_delay(mut self, delay: f32) -> Self {
        self.head.repeat_delay = seconds(delay);
        self
    }

    /// Plays every other iteration backwards.
    #[must_use]
    pub fn with_yoyo(mut self, yoyo: bool) -> Self {
        self.head.yoyo = yoyo;
        self
    }

    /// Multiplies the speed; 2 plays twice as fast.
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
        self.sync_children_fade();
        self
    }

    /// Called when the timeline leaves its start.
    #[must_use]
    pub fn with_on_start(mut self, callback: impl FnMut() + 'static) -> Self {
        self.events.start = Some(Box::new(callback));
        self
    }

    /// Called on every frame that moves the timeline.
    #[must_use]
    pub fn with_on_update(mut self, callback: impl FnMut() + 'static) -> Self {
        self.on_update = Some(Box::new(callback));
        self
    }

    /// Called when a new iteration begins.
    #[must_use]
    pub fn with_on_repeat(mut self, callback: impl FnMut() + 'static) -> Self {
        self.events.repeat = Some(Box::new(callback));
        self
    }

    /// Called when the timeline reaches its end playing forward.
    #[must_use]
    pub fn with_on_complete(mut self, callback: impl FnMut() + 'static) -> Self {
        self.events.complete = Some(Box::new(callback));
        self
    }

    /// Called when the timeline gets back to its start playing backwards.
    #[must_use]
    pub fn with_on_reverse_complete(mut self, callback: impl FnMut() + 'static) -> Self {
        self.events.reverse_complete = Some(Box::new(callback));
        self
    }

    fn resolve(&mut self, at: &At) -> f64 {
        match at {
            At::Start => 0.0,
            At::Time(time) => seconds(*time),
            At::End => self.head.duration,
            At::WithPrevious => self.last_start,
            At::AfterPrevious => self.last_end,
            At::Label(name) => match self.label_seconds(name) {
                Some(time) => time,
                None => {
                    let end = self.head.duration;
                    self.insert_label(name.clone(), end);
                    end
                }
            },
            At::Offset(anchor, by) => {
                let by = if by.is_finite() { f64::from(*by) } else { 0.0 };
                (self.resolve(anchor) + by).max(0.0)
            }
        }
    }

    /// Places `child` at `at`; a child's own delay is added to the position.
    pub fn add(&mut self, child: impl Playable + 'static, at: impl Into<At>) -> &mut Self {
        let at = at.into();
        let position = self.resolve(&at);
        let mut item: Box<dyn Playable> = Box::new(child);
        item.apply_defaults(&self.defaults);
        if self.children_fade() {
            item.apply_parent_fade(true);
        }
        let start = position + item.delay();
        let speed = item.speed();
        let held = item.is_held();
        let span = if speed > 0.0 {
            item.total_seconds() / speed
        } else {
            item.total_seconds()
        };
        let end = start + span;
        let index = self.children.partition_point(|c| c.start <= start);
        self.children.insert(
            index,
            Child {
                start,
                speed,
                held,
                over_from: over_from(start, speed, item.total_seconds()),
                item,
            },
        );
        self.over_by.truncate(index);
        let mut latest = self.over_by.last().copied().unwrap_or(f64::NEG_INFINITY);
        for child in self.children.iter().skip(index) {
            latest = latest.max(child.over_from);
            self.over_by.push(latest);
        }
        // Placed behind the playhead: the next render shows it where it is
        // by now, whatever the window below would say.
        if start < self.local_time {
            self.visit_all = true;
        }
        self.last_start = start;
        self.last_end = end;
        self.head.duration = self.head.duration.max(end);
        self
    }

    /// Places `children` from `at`, each one delayed by `stagger`.
    pub fn add_staggered<P: Playable + 'static>(
        &mut self,
        children: impl IntoIterator<Item = P>,
        stagger: &Stagger,
        at: impl Into<At>,
    ) -> &mut Self {
        let at = at.into();
        let base = self.resolve(&at);
        let children: Vec<P> = children.into_iter().collect();
        let delays = stagger.delays(children.len());
        for (child, delay) in children.into_iter().zip(delays) {
            self.add(child, At::Time(base as f32 + delay));
        }
        self
    }

    /// Calls `callback` when the playhead crosses `at`, in either direction.
    pub fn add_callback(
        &mut self,
        callback: impl FnMut() + 'static,
        at: impl Into<At>,
    ) -> &mut Self {
        self.add(CallbackChild(Box::new(callback), false), at)
    }

    /// Marks a position with a name.
    pub fn label(&mut self, name: impl Into<String>, at: impl Into<At>) -> &mut Self {
        let at = at.into();
        let time = self.resolve(&at);
        self.insert_label(name.into(), time);
        self
    }

    fn insert_label(&mut self, name: String, time: f64) {
        self.labels.retain(|(existing, _)| *existing != name);
        let index = self.labels.partition_point(|(_, t)| *t <= time);
        self.labels.insert(index, (name, time));
    }

    /// Pauses the timeline when it plays across `at`; a seek jumps over it.
    /// `callback` runs at that moment. [`play`](Self::play) goes on from there.
    pub fn add_pause(
        &mut self,
        at: impl Into<At>,
        callback: Option<Box<dyn FnMut()>>,
    ) -> &mut Self {
        let at = at.into();
        let time = self.resolve(&at);
        self.head.duration = self.head.duration.max(time);
        let index = self.pauses.partition_point(|p| p.time <= time);
        self.pauses.insert(index, PausePoint { time, callback });
        self
    }

    fn label_seconds(&self, name: &str) -> Option<f64> {
        self.labels
            .iter()
            .find(|(existing, _)| existing == name)
            .map(|(_, time)| *time)
    }

    /// Every label with its time, in order.
    pub fn labels(&self) -> Vec<(String, f32)> {
        self.labels
            .iter()
            .map(|(name, time)| (name.clone(), *time as f32))
            .collect()
    }

    /// The time of a label.
    pub fn label_time(&self, name: &str) -> Option<f32> {
        self.label_seconds(name).map(|time| time as f32)
    }

    /// The last label at or before the playhead.
    pub fn current_label(&self) -> Option<&str> {
        let time = self.head_local() + LABEL_TOLERANCE;
        self.label_before(time)
    }

    /// The first label after the playhead.
    pub fn next_label(&self) -> Option<&str> {
        let time = self.head_local() + LABEL_TOLERANCE;
        self.labels
            .iter()
            .find(|(_, t)| *t > time)
            .map(|(name, _)| name.as_str())
    }

    /// The last label before the playhead.
    pub fn previous_label(&self) -> Option<&str> {
        self.label_before(self.head_local() - LABEL_TOLERANCE)
    }

    fn label_before(&self, time: f64) -> Option<&str> {
        self.labels
            .iter()
            .rev()
            .find(|(_, t)| *t <= time)
            .map(|(name, _)| name.as_str())
    }

    fn head_local(&self) -> f64 {
        self.head.locate(self.head.total_time).local
    }

    /// Advances by `dt` seconds and returns whether more frames are needed.
    pub fn tick(&mut self, dt: f32) -> bool {
        if !self.is_active() {
            return false;
        }
        let step = root_step(dt);
        if step <= 0.0 && GLOBAL_TIME_SCALE.with(Cell::get) <= 0.0 {
            return false;
        }
        if self.scrub.is_some() {
            self.advance_scrub(step);
            return self.is_active();
        }
        if let Some(target) = self.head.advance(step) {
            let (time, paused_at) = self.stop_at_pause(target);
            let time = if self.head.reversed && time <= 0.0 {
                -1.0
            } else {
                time
            };
            self.render(time, true);
            if let Some(index) = paused_at {
                self.head.paused = true;
                if let Some(pause) = self.pauses.get_mut(index) {
                    fire(&mut pause.callback);
                }
            }
        }
        self.is_active()
    }

    fn advance_scrub(&mut self, step: f64) {
        let Some(scrub) = self.scrub.as_mut() else {
            return;
        };
        scrub.elapsed += step;
        let progress = if scrub.duration <= 0.0 {
            1.0
        } else {
            (scrub.elapsed / scrub.duration).min(1.0)
        };
        let eased = f64::from(scrub.ease.sample(progress as f32));
        let time = scrub.from + (scrub.to - scrub.from) * eased;
        if progress >= 1.0 {
            self.scrub = None;
        }
        self.render(time, true);
    }

    /// Limits a frame's move to the first pause point it crosses.
    fn stop_at_pause(&self, target: f64) -> (f64, Option<usize>) {
        if self.pauses.is_empty() {
            return (target, None);
        }
        let previous = self.head.total_time;
        let before = self.head.locate(previous);
        let after = self.head.locate(target);
        let cycle = self.head.duration + self.head.repeat_delay;
        let mirrored = |iteration: f64| self.head.yoyo && iteration % 2.0 == 1.0;
        let edge_of = |iteration: f64| {
            if mirrored(iteration) {
                0.0
            } else {
                self.head.duration
            }
        };
        let start_of = |iteration: f64| {
            if mirrored(iteration) {
                self.head.duration
            } else {
                0.0
            }
        };
        let time_in = |iteration: f64, local: f64| {
            iteration * cycle
                + if mirrored(iteration) {
                    self.head.duration - local
                } else {
                    local
                }
        };
        let same = before.iteration == after.iteration;
        let reversed = target < previous;
        let (first_end, second_start) = if reversed {
            (start_of(before.iteration), edge_of(after.iteration))
        } else {
            (edge_of(before.iteration), start_of(after.iteration))
        };
        let first_to = if same { after.local } else { first_end };
        if let Some(index) = self.first_pause(before.local, first_to) {
            let time = self.pauses.get(index).map_or(0.0, |p| p.time);
            return (time_in(before.iteration, time), Some(index));
        }
        if !same {
            if let Some(index) = self.first_pause(second_start, after.local) {
                let time = self.pauses.get(index).map_or(0.0, |p| p.time);
                return (time_in(after.iteration, time), Some(index));
            }
        }
        (target, None)
    }

    /// The first pause met going from `from` (excluded) to `to` (included).
    fn first_pause(&self, from: f64, to: f64) -> Option<usize> {
        if to > from {
            self.pauses
                .iter()
                .position(|p| p.time > from && p.time <= to)
        } else {
            self.pauses
                .iter()
                .rposition(|p| p.time < from && p.time >= to)
        }
    }

    /// Whether [`tick`](Self::tick) still has something to do.
    pub fn is_active(&self) -> bool {
        if self.head.killed {
            return false;
        }
        if self.scrub.is_some() {
            return true;
        }
        let done = if self.head.total() <= 0.0 {
            self.instant_done != self.head.reversed
        } else {
            self.head.at_end()
        };
        !self.head.paused && self.head.time_scale > 0.0 && !done
    }

    /// Playhead within the current iteration, in seconds.
    pub fn time(&self) -> f32 {
        self.head_local() as f32
    }

    /// Playhead over all iterations, in seconds.
    pub fn total_time(&self) -> f32 {
        self.head.total_time as f32
    }

    /// Seconds of one iteration: the end of the last child.
    pub fn duration(&self) -> f32 {
        self.head.duration as f32
    }

    /// Seconds of every iteration and pause together; infinite when repeating forever.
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
        self.scrub = None;
        self.head.paused = false;
        self.head.reversed = false;
    }

    /// Stops the clock where it is.
    pub fn pause(&mut self) {
        self.scrub = None;
        self.head.paused = true;
    }

    /// Plays backwards from where it is.
    pub fn reverse(&mut self) {
        self.scrub = None;
        self.head.paused = false;
        self.head.reversed = true;
    }

    /// Whether the timeline is paused.
    pub fn is_paused(&self) -> bool {
        self.head.paused
    }

    /// Whether the timeline is playing backwards.
    pub fn is_reversed(&self) -> bool {
        self.head.reversed
    }

    /// Goes back to the start, without the delay, and plays forward.
    pub fn restart(&mut self) {
        self.render(-1.0, false);
        self.completed = false;
        self.head.delay_left = 0.0;
        self.play();
    }

    fn target_seconds(&self, target: TimeTarget) -> Option<f64> {
        match target {
            TimeTarget::Time(time) => Some(seconds(time)),
            TimeTarget::Label(name) => self.label_seconds(&name),
        }
    }

    /// Jumps to a time or label without firing the callbacks of what was
    /// skipped. An unknown label does nothing.
    pub fn seek(&mut self, target: impl Into<TimeTarget>) {
        if let Some(time) = self.target_seconds(target.into()) {
            self.scrub = None;
            self.head.delay_left = 0.0;
            self.render(time, false);
        }
    }

    /// Jumps within the current iteration, without callbacks.
    pub fn set_progress(&mut self, progress: f32) {
        self.scrub = None;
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

    /// Moves the playhead to a time or label over `duration` seconds along
    /// `ease`, firing the callbacks it crosses, and stays paused there.
    pub fn tween_to(&mut self, target: impl Into<TimeTarget>, duration: f32, ease: Ease) {
        if let Some(to) = self.target_seconds(target.into()) {
            self.head.delay_left = 0.0;
            self.head.paused = true;
            self.scrub = Some(Scrub {
                from: self.head.total_time,
                to: to.min(self.head.total()),
                elapsed: 0.0,
                duration: seconds(duration),
                ease,
            });
        }
    }

    /// Whether the user asked for reduced motion, from now on. Under the
    /// short fade the whole timeline plays in at most
    /// [`REDUCED_MOTION_FADE`](super::REDUCED_MOTION_FADE) seconds and its
    /// children, nested timelines included, run linearly.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.head.reduced = reduced.then_some(self.head.reduced_policy);
        self.sync_children_fade();
    }

    /// Whether the children drop their curves: this timeline, or one above
    /// it, plays the short fade of reduced motion.
    fn children_fade(&self) -> bool {
        self.parent_fade || self.head.reduced == Some(ReducedMotion::ShortFade)
    }

    fn sync_children_fade(&mut self) {
        let fade = self.children_fade();
        for child in &mut self.children {
            child.item.apply_parent_fade(fade);
        }
    }

    /// Stops for good, leaving everything where it is. No more callbacks.
    pub fn kill(&mut self) {
        self.scrub = None;
        self.head.killed = true;
        self.waiters.finish(AnimationEnd::Killed);
        for child in &mut self.children {
            child.item.kill_all();
        }
    }

    /// Stops for good and restores everything from before the timeline, last
    /// child first.
    pub fn revert(&mut self) {
        self.scrub = None;
        self.head.killed = true;
        self.waiters.finish(AnimationEnd::Killed);
        for child in self.children.iter_mut().rev() {
            child.item.revert_all();
        }
    }

    /// A future for the end of the timeline; see [`AnimationEnd`].
    pub fn then(&mut self) -> AnimationDone {
        let already = if self.head.killed {
            Some(AnimationEnd::Killed)
        } else {
            self.completed.then_some(AnimationEnd::Completed)
        };
        self.waiters.wait(already)
    }

    fn render_children(&mut self, to: f64, events: bool) {
        let from = self.local_time;
        if to == from {
            return;
        }
        self.local_time = to;
        let forward = to > from;
        // Only the children around the move need it. One that starts after
        // both ends of the move is before its start and stays there. One that
        // was over at the earlier end (see `over_from`) was shown its end
        // when the playhead got there, and is still past it at the later end.
        // The rest are a run of the list, as it is sorted by start.
        let (earlier, later) = if forward { (from, to) } else { (to, from) };
        let (first, end) = if std::mem::take(&mut self.visit_all) {
            (0, self.children.len())
        } else {
            (
                self.over_by.partition_point(|over| *over <= earlier),
                self.children.partition_point(|c| c.start <= later),
            )
        };
        let Some(around) = self.children.get_mut(first..end) else {
            return;
        };
        let mut show = |child: &mut Child| {
            if child.held {
                return;
            }
            let local = if !forward && to <= child.start {
                -1.0
            } else {
                (to - child.start) * child.speed
            };
            child.item.render_at(local, events);
        };
        if forward {
            around.iter_mut().for_each(&mut show);
        } else {
            around.iter_mut().rev().for_each(&mut show);
        }
    }

    fn render_instant(&mut self, time: f64, events: bool) {
        let after = time >= 0.0;
        if after == self.instant_done {
            return;
        }
        self.instant_done = after;
        let local = if after { 0.0 } else { -1.0 };
        let mut show = |child: &mut Child| child.item.render_at(local, events);
        if after {
            self.children.iter_mut().for_each(&mut show);
        } else {
            self.children.iter_mut().rev().for_each(&mut show);
        }
        if after {
            if events {
                fire(&mut self.events.start);
                if let Some(callback) = self.on_update.as_mut() {
                    callback();
                }
            }
            self.reach_end(events);
        } else if events {
            fire(&mut self.events.reverse_complete);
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

    /// Shows `time`, in seconds over all iterations.
    fn render(&mut self, time: f64, events: bool) {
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
        if crossed {
            let duration = self.head.duration;
            let mirrored = |iteration: f64, head: &Playhead| head.yoyo && iteration % 2.0 == 1.0;
            let leave_at = if mirrored(before.iteration, &self.head) != forward {
                duration
            } else {
                0.0
            };
            let enter_at = if mirrored(place.iteration, &self.head) != forward {
                0.0
            } else {
                duration
            };
            // Finish what the old iteration owes, with its callbacks; then
            // put the children where the new one begins, silently.
            self.render_children(leave_at, events);
            self.render_children(enter_at, false);
        }
        self.render_children(place.local, events);
        if events && previous == 0.0 && time > 0.0 {
            fire(&mut self.events.start);
        }
        if events {
            if let Some(callback) = self.on_update.as_mut() {
                callback();
            }
        }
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

const LABEL_TOLERANCE: f64 = 1e-6;

impl Playable for Timeline {
    fn inspect(&self) -> Option<PlayableInspect> {
        let head = &self.head;
        Some(PlayableInspect {
            kind: "timeline",
            time: head.total_time as f32,
            duration: finite_length(head.total(), head.duration),
            labels: self.labels(),
        })
    }
    fn scrub_to(&mut self, time: f32) -> bool {
        self.seek(time);
        true
    }
    fn set_held(&mut self, held: bool) -> bool {
        if held {
            self.pause();
        } else if self.is_reversed() {
            self.reverse();
        } else {
            self.play();
        }
        true
    }
    fn set_speed(&mut self, speed: f32) -> bool {
        self.set_time_scale(speed);
        true
    }
    fn apply_reduced_motion(&mut self, reduced: bool) {
        self.set_reduced_motion(reduced);
    }
    fn apply_parent_fade(&mut self, fade: bool) {
        self.parent_fade = fade;
        self.sync_children_fade();
    }
    fn tick(&mut self, dt: f32) -> bool {
        Timeline::tick(self, dt)
    }
    fn is_active(&self) -> bool {
        Timeline::is_active(self)
    }
    fn delay(&self) -> f64 {
        self.head.delay
    }
    fn total_seconds(&self) -> f64 {
        self.head.total()
    }
    fn speed(&self) -> f64 {
        self.head.time_scale
    }
    fn is_held(&self) -> bool {
        self.head.paused
    }
    fn render_at(&mut self, time: f64, events: bool) {
        self.render(time, events);
    }
    // Its children were placed when added: filling a duration in now would
    // stretch them over the places of their neighbors.
    fn apply_defaults(&mut self, _defaults: &TimelineDefaults) {}
    fn kill_all(&mut self) {
        self.kill();
    }
    fn revert_all(&mut self) {
        self.revert();
    }
}
