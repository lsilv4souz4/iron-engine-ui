//! Animation tied to scrolling.
//!
//! A [`ScrollTimeline`] maps a range of scroll offsets to a progress from 0 to
//! 1; a [`ViewTimeline`] takes that range from where a widget sits in the
//! content. Either can drive an animation (`with_animation`), fire callbacks,
//! pin a widget or snap the scroll.
//!
//! Nothing here polls. The timelines listen to the [`ScrollState`] and only run
//! when the offset, the extents or a tracked box changes, so a stopped page
//! costs nothing. Only the parts that need time (a smoothed scrub, a played
//! animation, the wait before snapping) ask for frames, through a
//! [`MotionScope::drive`](crate::animate::MotionScope::drive).
//!
//! The timelines are handles: clones share one timeline, and it stops once the
//! last one is dropped. Keep one, or hand it to a scope or an [`Md3ScrollPin`].

use crate::animate::{Md3Animated, MotionProps};
use crate::prelude::*;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::scroll_controller::{ScrollAxis, ScrollBehavior, ScrollState};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::CssValue;
use iron_engine_core::layout::{LayoutEngine, NodeId};
use md3_design::motion::{
    global_time_scale, Playable, ReducedMotion, Timeline, TimelineDefaults, REDUCED_MOTION_FADE,
};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use iron_engine_core::core::prop::HostWake;
use iron_engine_core::core::widget::FlexContainer;

/// Seconds without scrolling before a snap starts.
const SNAP_DELAY: f32 = 0.15;
/// Progress difference below which a smoothed scrub has arrived.
const SMOOTH_EPSILON: f32 = 1e-4;

/// One end of a [`ScrollTimeline`], in the scroll range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollEdge {
    /// An offset in dp.
    Offset(f32),
    /// A percentage of the scroll range (0 to 100).
    Percent(f32),
    /// A distance in dp before the end of the scroll range.
    FromEnd(f32),
}

/// How the animation follows the progress.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum ScrollScrub {
    /// It does not: use [`ScrollActions`] to play it.
    Off,
    /// Exactly, on the same frame as the scroll.
    #[default]
    Direct,
    /// It catches up over about this many seconds.
    Smooth(f32),
}

/// What happens to the animation at a crossing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollAction {
    /// Nothing.
    #[default]
    None,
    /// Plays forward.
    Play,
    /// Stops where it is.
    Pause,
    /// Continues in the direction it had.
    Resume,
    /// Goes back to the start and stops.
    Reset,
    /// Plays forward from the start.
    Restart,
    /// Goes to the end and stops.
    Complete,
    /// Plays backward.
    Reverse,
}

/// The [`ScrollAction`] for each crossing of the range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScrollActions {
    /// Scrolling forward past the start.
    pub on_enter: ScrollAction,
    /// Scrolling forward past the end.
    pub on_leave: ScrollAction,
    /// Scrolling backward past the end.
    pub on_enter_back: ScrollAction,
    /// Scrolling backward past the start.
    pub on_leave_back: ScrollAction,
}

/// Where the scroll settles after it stops, as progress values.
#[derive(Debug, Clone, PartialEq)]
pub enum ScrollSnap {
    /// Multiples of this progress step (0.25 gives 0, 0.25, 0.5...).
    Step(f32),
    /// These progress values, each from 0 to 1.
    Values(Vec<f32>),
}

/// One end of a [`ViewTimeline`]: the scroll offset where a point of the widget
/// meets a point of the viewport. Both are fractions, 0 at the start and 1 at
/// the end along the scroll axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewEdge {
    element: f32,
    viewport: f32,
    offset: f32,
}

impl ViewEdge {
    /// The point `element` of the widget meeting the point `viewport` of the viewport.
    pub fn new(element: f32, viewport: f32) -> Self {
        Self {
            element,
            viewport,
            offset: 0.0,
        }
    }

    /// Adds `dp` to the resulting scroll offset (builder).
    #[must_use]
    pub fn with_offset(mut self, dp: f32) -> Self {
        self.offset = dp;
        self
    }

    fn resolve(self, start: f32, length: f32, viewport: f32) -> f32 {
        start + self.element * length - self.viewport * viewport + self.offset
    }
}

/// The part of a widget's trip through the viewport that a [`ViewTimeline`]
/// spans. The first four are the named ranges of CSS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewRange {
    /// From the first pixel entering to the last pixel leaving.
    Cover,
    /// While it is fully inside the viewport, or fills it when taller.
    Contain,
    /// While it enters.
    Entry,
    /// While it leaves.
    Exit,
    /// Between two chosen edges.
    Between(ViewEdge, ViewEdge),
}

impl ViewRange {
    fn resolve(self, start: f32, length: f32, viewport: f32) -> (f32, f32) {
        let at = |element, view| ViewEdge::new(element, view).resolve(start, length, viewport);
        match self {
            Self::Cover => (at(0.0, 1.0), at(1.0, 0.0)),
            Self::Contain => {
                let (a, b) = (at(1.0, 1.0), at(0.0, 0.0));
                (a.min(b), a.max(b))
            }
            Self::Entry => (at(0.0, 1.0), at(1.0, 1.0)),
            Self::Exit => (at(0.0, 0.0), at(1.0, 0.0)),
            Self::Between(a, b) => (
                a.resolve(start, length, viewport),
                b.resolve(start, length, viewport),
            ),
        }
    }
}

/// A debug mark: where one end of a range currently is in the viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollMarker {
    /// `"start"` or `"end"`.
    pub label: &'static str,
    /// Distance in dp from the start of the viewport (negative: above it).
    pub position: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Span {
    Scroll(ScrollEdge, ScrollEdge),
    View(ViewRange),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Before,
    Active,
    After,
}

type Callback = Option<Box<dyn FnMut()>>;
type ValueCallback = Option<Box<dyn FnMut(f32)>>;

#[derive(Default)]
struct Callbacks {
    enter: Callback,
    leave: Callback,
    enter_back: Callback,
    leave_back: Callback,
    refresh: Callback,
    update: ValueCallback,
    toggle: Option<Box<dyn FnMut(bool)>>,
    snap: ValueCallback,
}

struct Inner {
    state: ScrollState,
    axis: Cell<ScrollAxis>,
    span: Cell<Span>,
    target: Cell<Option<WidgetId>>,
    scrub: Cell<ScrollScrub>,
    actions: Cell<ScrollActions>,
    snap: RefCell<Option<ScrollSnap>>,
    snap_wait: Cell<Option<f32>>,
    animation: RefCell<Option<Box<dyn Playable>>>,
    callbacks: RefCell<Callbacks>,
    bounds: Cell<Option<(f32, f32)>>,
    offset: Cell<Option<f32>>,
    phase: Cell<Phase>,
    progress: Cell<f32>,
    scrubbed: Cell<f32>,
    time: Cell<f64>,
    rate: Cell<f64>,
    last_rate: Cell<f64>,
    reduced: Cell<bool>,
    policy: Cell<ReducedMotion>,
    notify: RefCell<Vec<Rc<dyn Fn()>>>,
    observer: RefCell<Option<Rc<dyn Fn()>>>,
    killed: Cell<bool>,
    unevaluated: Cell<bool>,
    pin: RefCell<Option<PinLink>>,
}

/// What a timeline updates in the widget it pins.
struct PinLink {
    props: MotionProps,
    flags: DirtyFlags,
    spacing: Rc<Cell<f32>>,
}

impl Inner {
    fn along(&self, pair: (f32, f32)) -> f32 {
        match self.axis.get() {
            ScrollAxis::Vertical => pair.1,
            ScrollAxis::Horizontal => pair.0,
        }
    }

    fn current_offset(&self) -> f32 {
        self.along((self.state.offset_x(), self.state.offset()))
    }

    fn spacing(&self) -> f32 {
        self.pin
            .borrow()
            .as_ref()
            .map_or(0.0, |pin| pin.spacing.get())
    }

    fn compute_bounds(&self) -> Option<(f32, f32)> {
        let (start, end) = match self.span.get() {
            Span::Scroll(start, end) => {
                let needs_range =
                    !matches!((start, end), (ScrollEdge::Offset(_), ScrollEdge::Offset(_)));
                let max = self.along(self.state.max_offset());
                if needs_range && self.along(self.state.viewport()) <= 0.0 {
                    return None;
                }
                let at = |edge| match edge {
                    ScrollEdge::Offset(dp) => dp,
                    ScrollEdge::Percent(percent) => max * percent / 100.0,
                    ScrollEdge::FromEnd(dp) => max - dp,
                };
                (at(start), at(end))
            }
            Span::View(range) => {
                let rect = self.state.target_rect(self.target.get()?)?;
                let (origin, length) = match self.axis.get() {
                    ScrollAxis::Vertical => (rect.y, rect.height),
                    ScrollAxis::Horizontal => (rect.x, rect.width),
                };
                // The reserved space is not part of the widget.
                let length = (length - self.spacing()).max(0.0);
                range.resolve(origin, length, self.along(self.state.viewport()))
            }
        };
        (start.is_finite() && end.is_finite()).then_some((start, end))
    }

    fn fire(&self, slot: fn(&mut Callbacks) -> &mut Callback) {
        // Taken out while it runs: a callback may touch this timeline.
        let taken = slot(&mut self.callbacks.borrow_mut()).take();
        if let Some(mut callback) = taken {
            callback();
            let mut callbacks = self.callbacks.borrow_mut();
            let place = slot(&mut callbacks);
            if place.is_none() {
                *place = Some(callback);
            }
        }
    }

    fn fire_value(&self, slot: fn(&mut Callbacks) -> &mut ValueCallback, value: f32) {
        let taken = slot(&mut self.callbacks.borrow_mut()).take();
        if let Some(mut callback) = taken {
            callback(value);
            let mut callbacks = self.callbacks.borrow_mut();
            let place = slot(&mut callbacks);
            if place.is_none() {
                *place = Some(callback);
            }
        }
    }

    fn fire_toggle(&self, active: bool) {
        let taken = self.callbacks.borrow_mut().toggle.take();
        if let Some(mut callback) = taken {
            callback(active);
            let mut callbacks = self.callbacks.borrow_mut();
            if callbacks.toggle.is_none() {
                callbacks.toggle = Some(callback);
            }
        }
    }

    fn poke(&self) {
        // The pinned widget may be in the content that scrolled, which is
        // not asked again just because its view moved.
        if let Some(pin) = self.pin.borrow().as_ref() {
            pin.flags.mark(Dirty::TICK);
        }
        let notify = self.notify.borrow().clone();
        for notify in notify {
            notify();
        }
    }

    fn total(&self) -> f64 {
        self.animation
            .borrow()
            .as_ref()
            .map_or(0.0, |animation| animation.total_seconds())
    }

    fn render(&self, time: f64, events: bool) {
        if let Some(animation) = self.animation.borrow_mut().as_mut() {
            animation.render_at(time, events);
        }
    }

    fn show_scrubbed(&self, value: f32) {
        self.scrubbed.set(value);
        if self.scrub.get() != ScrollScrub::Off {
            let time = f64::from(value) * self.total();
            self.time.set(time);
            self.render(time, false);
        }
    }

    fn act(&self, action: ScrollAction) {
        let total = self.total();
        match action {
            ScrollAction::None => return,
            ScrollAction::Play => self.set_rate(1.0),
            ScrollAction::Reverse => self.set_rate(-1.0),
            ScrollAction::Pause => self.rate.set(0.0),
            ScrollAction::Resume => {
                let last = self.last_rate.get();
                self.set_rate(if last == 0.0 { 1.0 } else { last });
            }
            ScrollAction::Reset => {
                self.rate.set(0.0);
                self.time.set(0.0);
                self.render(0.0, false);
            }
            ScrollAction::Restart => {
                self.time.set(0.0);
                self.render(0.0, false);
                self.set_rate(1.0);
            }
            ScrollAction::Complete => {
                self.rate.set(0.0);
                self.time.set(total);
                self.render(total, false);
            }
        }
        self.apply_reduced_rate(total);
        if self.rate.get() != 0.0 {
            self.poke();
        }
    }

    fn set_rate(&self, rate: f64) {
        self.rate.set(rate);
        self.last_rate.set(rate);
    }

    /// Under reduced motion a played animation lands at once or takes a short fade.
    fn apply_reduced_rate(&self, total: f64) {
        let rate = self.rate.get();
        if !self.reduced.get() || rate == 0.0 {
            return;
        }
        match self.policy.get() {
            ReducedMotion::JumpToEnd => {
                let time = if rate > 0.0 { total } else { 0.0 };
                self.rate.set(0.0);
                self.time.set(time);
                self.render(time, true);
            }
            ReducedMotion::ShortFade => {
                let fade = f64::from(REDUCED_MOTION_FADE);
                self.rate.set(rate.signum() * (total / fade).max(1.0));
            }
        }
    }

    fn cross(&self, from: Phase, to: Phase) {
        let actions = self.actions.get();
        if from == to {
            return;
        }
        let was_active = from == Phase::Active;
        match (from, to) {
            (Phase::Before, _) => {
                self.fire(|c| &mut c.enter);
                self.act(actions.on_enter);
                if to == Phase::After {
                    self.fire(|c| &mut c.leave);
                    self.act(actions.on_leave);
                }
            }
            (Phase::After, _) => {
                self.fire(|c| &mut c.enter_back);
                self.act(actions.on_enter_back);
                if to == Phase::Before {
                    self.fire(|c| &mut c.leave_back);
                    self.act(actions.on_leave_back);
                }
            }
            (Phase::Active, Phase::After) => {
                self.fire(|c| &mut c.leave);
                self.act(actions.on_leave);
            }
            (Phase::Active, Phase::Before) => {
                self.fire(|c| &mut c.leave_back);
                self.act(actions.on_leave_back);
            }
            (Phase::Active, Phase::Active) => {}
        }
        let is_active = to == Phase::Active;
        if was_active != is_active {
            self.fire_toggle(is_active);
        }
    }

    /// Brings everything in line with the scroll state.
    fn evaluate(&self, forced: bool) {
        if self.killed.get() {
            return;
        }
        let Some((start, end)) = self.compute_bounds() else {
            return;
        };
        let first = self.unevaluated.replace(false);
        let offset = self.current_offset();
        let moved_bounds = self.bounds.replace(Some((start, end))) != Some((start, end));
        let moved_offset = self.offset.replace(Some(offset)) != Some(offset);
        if !forced && !moved_bounds && !moved_offset {
            return;
        }
        self.sync_pin(start, end, offset);
        let progress = if end > start {
            ((offset - start) / (end - start)).clamp(0.0, 1.0)
        } else if offset >= start {
            1.0
        } else {
            0.0
        };
        let phase = if offset < start {
            Phase::Before
        } else if offset >= end {
            Phase::After
        } else {
            Phase::Active
        };
        let previous = self.phase.replace(phase);
        self.cross(previous, phase);
        let changed = self.progress.replace(progress) != progress;
        match self.scrub.get() {
            ScrollScrub::Off => self.scrubbed.set(progress),
            ScrollScrub::Direct => self.show_scrubbed(progress),
            ScrollScrub::Smooth(_) if self.reduced.get() => self.show_scrubbed(progress),
            ScrollScrub::Smooth(_) => {
                if self.scrubbed.get() != progress {
                    self.poke();
                }
            }
        }
        if changed {
            self.fire_value(|c| &mut c.update, progress);
        }
        if moved_offset && !first && self.snap.borrow().is_some() {
            self.snap_wait.set(Some(SNAP_DELAY));
            self.poke();
        }
        if moved_bounds {
            self.fire(|c| &mut c.refresh);
        }
    }

    /// Moves the pinned widget and resizes its reserved space.
    fn sync_pin(&self, start: f32, end: f32, offset: f32) {
        let pin = self.pin.borrow();
        let Some(pin) = pin.as_ref() else {
            return;
        };
        let distance = (end - start).max(0.0);
        let shift = (offset - start).clamp(0.0, distance);
        let value = match self.axis.get() {
            ScrollAxis::Vertical => &pin.props.y,
            ScrollAxis::Horizontal => &pin.props.x,
        };
        value.set(shift);
        if (pin.spacing.get() - distance).abs() > 0.01 {
            pin.spacing.set(distance);
            pin.flags.mark(Dirty::LAYOUT | Dirty::PAINT);
            self.poke();
        }
    }

    fn snap_target(&self) -> Option<f32> {
        let snap = self.snap.borrow();
        let progress = self.progress.get();
        match snap.as_ref()? {
            ScrollSnap::Step(step) if *step > 0.0 => {
                Some(((progress / step).round() * step).clamp(0.0, 1.0))
            }
            ScrollSnap::Step(_) => None,
            ScrollSnap::Values(values) => values
                .iter()
                .copied()
                .min_by(|a, b| (a - progress).abs().total_cmp(&(b - progress).abs())),
        }
    }

    fn run_snap(&self) {
        if self.phase.get() != Phase::Active {
            return;
        }
        let (Some(target), Some((start, end))) = (self.snap_target(), self.bounds.get()) else {
            return;
        };
        let destination = start + target * (end - start);
        if (destination - self.current_offset()).abs() < 0.5 {
            return;
        }
        let (x, y) = match self.axis.get() {
            ScrollAxis::Vertical => (self.state.offset_x(), destination),
            ScrollAxis::Horizontal => (destination, self.state.offset()),
        };
        self.state
            .request_scroll_to_with(x, y, ScrollBehavior::Smooth);
        self.fire_value(|c| &mut c.snap, target);
    }

    fn step_smooth(&self, dt: f32) -> bool {
        let ScrollScrub::Smooth(seconds) = self.scrub.get() else {
            return false;
        };
        let target = self.progress.get();
        let shown = self.scrubbed.get();
        if shown == target {
            return false;
        }
        // About 98% of the way in `seconds`.
        let rate = 4.0 / seconds.max(0.001);
        let next = shown + (target - shown) * (1.0 - (-rate * dt).exp());
        if (next - target).abs() < SMOOTH_EPSILON || self.reduced.get() {
            self.show_scrubbed(target);
            false
        } else {
            self.show_scrubbed(next);
            true
        }
    }

    fn step_playhead(&self, dt: f32) -> bool {
        let rate = self.rate.get();
        if rate == 0.0 {
            return false;
        }
        let total = self.total();
        let time = (self.time.get() + f64::from(dt) * rate).clamp(0.0, total);
        self.time.set(time);
        self.render(time, true);
        let finished = (rate > 0.0 && time >= total) || (rate < 0.0 && time <= 0.0);
        if finished {
            self.rate.set(0.0);
        }
        !finished
    }

    fn step_snap(&self, dt: f32) -> bool {
        let Some(wait) = self.snap_wait.get() else {
            return false;
        };
        let left = wait - dt;
        if left > 0.0 {
            self.snap_wait.set(Some(left));
            return true;
        }
        self.snap_wait.set(None);
        self.run_snap();
        // One more frame, so the view measures and applies the request.
        true
    }

    fn tick(&self, dt: f32) -> bool {
        if self.killed.get() {
            return false;
        }
        if self.unevaluated.get() {
            self.evaluate(true);
        }
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 } * global_time_scale();
        let smooth = self.step_smooth(dt);
        let playing = self.step_playhead(dt);
        let snapping = self.step_snap(dt);
        smooth || playing || snapping
    }

    fn is_active(&self) -> bool {
        !self.killed.get()
            && (self.rate.get() != 0.0
                || self.snap_wait.get().is_some()
                || (matches!(self.scrub.get(), ScrollScrub::Smooth(_))
                    && self.scrubbed.get() != self.progress.get()))
    }

    fn kill(&self) {
        self.killed.set(true);
        self.rate.set(0.0);
        self.snap_wait.set(None);
        self.observer.borrow_mut().take();
        if let Some(target) = self.target.get() {
            self.state.untrack_target(target);
        }
    }
}

fn new_inner(state: &ScrollState, span: Span) -> Rc<Inner> {
    let inner = Rc::new(Inner {
        state: state.clone(),
        axis: Cell::new(ScrollAxis::Vertical),
        span: Cell::new(span),
        target: Cell::new(None),
        scrub: Cell::new(ScrollScrub::Direct),
        actions: Cell::new(ScrollActions::default()),
        snap: RefCell::new(None),
        snap_wait: Cell::new(None),
        animation: RefCell::new(None),
        callbacks: RefCell::default(),
        bounds: Cell::new(None),
        offset: Cell::new(None),
        phase: Cell::new(Phase::Before),
        progress: Cell::new(0.0),
        scrubbed: Cell::new(0.0),
        time: Cell::new(0.0),
        rate: Cell::new(0.0),
        last_rate: Cell::new(0.0),
        reduced: Cell::new(false),
        policy: Cell::new(ReducedMotion::default()),
        notify: RefCell::default(),
        observer: RefCell::new(None),
        killed: Cell::new(false),
        unevaluated: Cell::new(true),
        pin: RefCell::new(None),
    });
    let weak: Weak<Inner> = Rc::downgrade(&inner);
    let observer: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(inner) = weak.upgrade() {
            inner.evaluate(false);
        }
    });
    state.observe(&observer);
    *inner.observer.borrow_mut() = Some(observer);
    inner
}

/// Whatever a [`MotionScope`](crate::animate::MotionScope) can drive for
/// scrolling: it says when it needs frames.
pub trait ScrollDriven: Playable + Clone + 'static {
    /// Called when frames are needed, so whoever ticks this can wake up.
    fn set_notify(&self, notify: Rc<dyn Fn()>);
}

/// The configuration both kinds of timeline share.
macro_rules! timeline_builders {
    () => {
        /// The axis that drives it; vertical by default (builder).
        #[must_use]
        pub fn with_axis(self, axis: ScrollAxis) -> Self {
            self.core().axis.set(axis);
            self
        }

        /// How the animation follows the progress (builder).
        #[must_use]
        pub fn with_scrub(self, scrub: ScrollScrub) -> Self {
            self.core().scrub.set(scrub);
            self
        }

        /// Plays the animation at the crossings instead of scrubbing it (builder).
        #[must_use]
        pub fn with_actions(self, actions: ScrollActions) -> Self {
            self.core().actions.set(actions);
            self.core().scrub.set(ScrollScrub::Off);
            self
        }

        /// The animation this timeline controls (builder).
        #[must_use]
        pub fn with_animation(self, animation: impl Playable + 'static) -> Self {
            *self.core().animation.borrow_mut() = Some(Box::new(animation));
            self
        }

        /// Where the scroll settles after it stops (builder).
        #[must_use]
        pub fn with_snap(self, snap: ScrollSnap) -> Self {
            *self.core().snap.borrow_mut() = Some(snap);
            self
        }

        /// Settles on the labels of `timeline`, at their share of its length (builder).
        #[must_use]
        pub fn with_snap_to_labels(self, timeline: &Timeline) -> Self {
            let total = timeline.total_seconds();
            if total > 0.0 {
                let values = timeline
                    .labels()
                    .into_iter()
                    .map(|(_, time)| ((f64::from(time) / total) as f32).clamp(0.0, 1.0))
                    .collect();
                *self.core().snap.borrow_mut() = Some(ScrollSnap::Values(values));
            }
            self
        }

        /// What a played animation does under reduced motion; a short fade by
        /// default. Scrubbing stays, since the user is the one moving it (builder).
        #[must_use]
        pub fn with_reduced_motion_policy(self, policy: ReducedMotion) -> Self {
            self.core().policy.set(policy);
            self
        }

        /// Called on scrolling forward past the start (builder).
        #[must_use]
        pub fn with_on_enter(self, callback: impl FnMut() + 'static) -> Self {
            self.core().callbacks.borrow_mut().enter = Some(Box::new(callback));
            self
        }

        /// Called on scrolling forward past the end (builder).
        #[must_use]
        pub fn with_on_leave(self, callback: impl FnMut() + 'static) -> Self {
            self.core().callbacks.borrow_mut().leave = Some(Box::new(callback));
            self
        }

        /// Called on scrolling backward past the end (builder).
        #[must_use]
        pub fn with_on_enter_back(self, callback: impl FnMut() + 'static) -> Self {
            self.core().callbacks.borrow_mut().enter_back = Some(Box::new(callback));
            self
        }

        /// Called on scrolling backward past the start (builder).
        #[must_use]
        pub fn with_on_leave_back(self, callback: impl FnMut() + 'static) -> Self {
            self.core().callbacks.borrow_mut().leave_back = Some(Box::new(callback));
            self
        }

        /// Called with the progress whenever it changes (builder).
        #[must_use]
        pub fn with_on_update(self, callback: impl FnMut(f32) + 'static) -> Self {
            self.core().callbacks.borrow_mut().update = Some(Box::new(callback));
            self
        }

        /// Called with `true` on entering the range and `false` on leaving (builder).
        #[must_use]
        pub fn with_on_toggle(self, callback: impl FnMut(bool) + 'static) -> Self {
            self.core().callbacks.borrow_mut().toggle = Some(Box::new(callback));
            self
        }

        /// Called whenever the range is measured anew (builder).
        #[must_use]
        pub fn with_on_refresh(self, callback: impl FnMut() + 'static) -> Self {
            self.core().callbacks.borrow_mut().refresh = Some(Box::new(callback));
            self
        }

        /// Called with the progress value a snap is heading to (builder).
        #[must_use]
        pub fn with_on_snap(self, callback: impl FnMut(f32) + 'static) -> Self {
            self.core().callbacks.borrow_mut().snap = Some(Box::new(callback));
            self
        }
    };
}

/// Progress from 0 to 1 over a range of scroll offsets.
///
/// ```
/// use iron_controls::scroll_timeline::{ScrollEdge, ScrollTimeline};
/// use iron_engine_core::core::scroll_controller::ScrollState;
///
/// let state = ScrollState::new();
/// let timeline = ScrollTimeline::new(&state)
///     .with_range(ScrollEdge::Offset(100.0), ScrollEdge::Offset(300.0));
/// state.store(0.0, 200.0);
/// assert_eq!(timeline.progress(), 0.5);
/// ```
#[derive(Clone)]
pub struct ScrollTimeline(Rc<Inner>);

impl std::fmt::Debug for ScrollTimeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScrollTimeline")
            .field("bounds", &self.0.bounds.get())
            .field("progress", &self.0.progress.get())
            .finish_non_exhaustive()
    }
}

impl ScrollTimeline {
    /// A timeline over the whole scroll range of `state`.
    pub fn new(state: &ScrollState) -> Self {
        Self(new_inner(
            state,
            Span::Scroll(ScrollEdge::Offset(0.0), ScrollEdge::FromEnd(0.0)),
        ))
    }

    fn core(&self) -> &Rc<Inner> {
        &self.0
    }

    /// Where it starts and ends (builder).
    #[must_use]
    pub fn with_range(self, start: ScrollEdge, end: ScrollEdge) -> Self {
        self.0.span.set(Span::Scroll(start, end));
        self
    }

    timeline_builders!();

    /// The progress, from 0 to 1, right now.
    pub fn progress(&self) -> f32 {
        if self.0.unevaluated.get() {
            self.0.evaluate(true);
        }
        self.0.progress.get()
    }

    /// The progress the animation shows; behind [`progress`](Self::progress)
    /// during a smoothed scrub.
    pub fn scrubbed(&self) -> f32 {
        self.0.scrubbed.get()
    }

    /// The range in scroll offsets; `None` until it can be measured.
    pub fn bounds(&self) -> Option<(f32, f32)> {
        if self.0.unevaluated.get() {
            self.0.evaluate(true);
        }
        self.0.bounds.get()
    }

    /// How far the pinned widget is shifted now, in dp.
    pub fn pin_shift(&self) -> f32 {
        let (Some((start, end)), offset) = (self.bounds(), self.0.current_offset()) else {
            return 0.0;
        };
        (offset - start).clamp(0.0, (end - start).max(0.0))
    }

    /// Measures again. Layout changes in the scroll view do this by themselves;
    /// this is for anything the view cannot see.
    pub fn refresh(&self) {
        self.0.evaluate(true);
    }

    /// Where the two ends of the range are in the viewport now.
    pub fn markers(&self) -> Vec<ScrollMarker> {
        let Some((start, end)) = self.bounds() else {
            return Vec::new();
        };
        let offset = self.0.current_offset();
        vec![
            ScrollMarker {
                label: "start",
                position: start - offset,
            },
            ScrollMarker {
                label: "end",
                position: end - offset,
            },
        ]
    }

    /// Advances smoothing, playback and snapping by `dt` seconds. Unneeded
    /// with a [`MotionScope`](crate::animate::MotionScope).
    pub fn tick(&self, dt: f32) -> bool {
        self.0.tick(dt)
    }

    /// Stops for good, leaving everything where it is.
    pub fn kill(&self) {
        self.0.kill();
    }

    /// Stops for good and restores the animation.
    pub fn revert(&self) {
        self.0.kill();
        if let Some(animation) = self.0.animation.borrow_mut().as_mut() {
            animation.revert_all();
        }
        let pin = self.0.pin.borrow();
        if let Some(pin) = pin.as_ref() {
            pin.props.x.set(0.0);
            pin.props.y.set(0.0);
            pin.spacing.set(0.0);
            pin.flags.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Pins `content` for the length of the range, keeping the room it needs
    /// so that nothing around it moves.
    pub fn pin(&self, content: impl Widget + 'static) -> Md3ScrollPin {
        Md3ScrollPin::new(self.clone(), content)
    }
}

impl Playable for ScrollTimeline {
    fn tick(&mut self, dt: f32) -> bool {
        self.0.tick(dt)
    }
    fn is_active(&self) -> bool {
        self.0.is_active()
    }
    fn delay(&self) -> f64 {
        0.0
    }
    fn total_seconds(&self) -> f64 {
        self.0.total()
    }
    fn speed(&self) -> f64 {
        1.0
    }
    fn is_held(&self) -> bool {
        false
    }
    fn render_at(&mut self, _time: f64, _events: bool) {}
    fn apply_defaults(&mut self, _defaults: &TimelineDefaults) {}
    fn kill_all(&mut self) {
        self.kill();
    }
    fn revert_all(&mut self) {
        self.revert();
    }
    fn apply_reduced_motion(&mut self, reduced: bool) {
        self.0.reduced.set(reduced);
        if let Some(animation) = self.0.animation.borrow_mut().as_mut() {
            animation.apply_reduced_motion(reduced);
        }
    }
}

impl ScrollDriven for ScrollTimeline {
    fn set_notify(&self, notify: Rc<dyn Fn()>) {
        self.0.notify.borrow_mut().push(notify);
    }
}

/// Progress from 0 to 1 as a widget travels through the viewport.
///
/// Reads like a [`ScrollTimeline`], whose methods it shares through `Deref`.
#[derive(Clone, Debug)]
pub struct ViewTimeline(ScrollTimeline);

impl std::ops::Deref for ViewTimeline {
    type Target = ScrollTimeline;
    fn deref(&self) -> &ScrollTimeline {
        &self.0
    }
}

impl ViewTimeline {
    /// A timeline over [`ViewRange::Cover`]. Name its widget with
    /// [`with_target`](Self::with_target), or let [`pin`](ScrollTimeline::pin) do it.
    pub fn new(state: &ScrollState) -> Self {
        Self(ScrollTimeline(new_inner(
            state,
            Span::View(ViewRange::Cover),
        )))
    }

    fn core(&self) -> &Rc<Inner> {
        &(self.0).0
    }

    /// The widget it follows, inside the content of the scroll view (builder).
    #[must_use]
    pub fn with_target(self, target: WidgetId) -> Self {
        self.core().target.set(Some(target));
        self.core().state.track_target(target);
        self
    }

    /// The part of the trip it spans (builder).
    #[must_use]
    pub fn with_view_range(self, range: ViewRange) -> Self {
        self.core().span.set(Span::View(range));
        self
    }

    timeline_builders!();

    /// Pins `content` for the length of the range, keeping the room it needs
    /// so that nothing around it moves. The range is measured from the pin.
    pub fn pin(&self, content: impl Widget + 'static) -> Md3ScrollPin {
        let pin = Md3ScrollPin::new(self.0.clone(), content);
        self.core().target.set(Some(pin.id()));
        self.core().state.track_target(pin.id());
        pin
    }
}

impl Playable for ViewTimeline {
    fn tick(&mut self, dt: f32) -> bool {
        Playable::tick(&mut self.0, dt)
    }
    fn is_active(&self) -> bool {
        Playable::is_active(&self.0)
    }
    fn delay(&self) -> f64 {
        0.0
    }
    fn total_seconds(&self) -> f64 {
        Playable::total_seconds(&self.0)
    }
    fn speed(&self) -> f64 {
        1.0
    }
    fn is_held(&self) -> bool {
        false
    }
    fn render_at(&mut self, _time: f64, _events: bool) {}
    fn apply_defaults(&mut self, _defaults: &TimelineDefaults) {}
    fn kill_all(&mut self) {
        self.0.kill();
    }
    fn revert_all(&mut self) {
        self.0.revert();
    }
    fn apply_reduced_motion(&mut self, reduced: bool) {
        Playable::apply_reduced_motion(&mut self.0, reduced);
    }
}

impl ScrollDriven for ViewTimeline {
    fn set_notify(&self, notify: Rc<dyn Fn()>) {
        self.0.set_notify(notify);
    }
}

type BatchCallback = Option<Box<dyn FnMut(&[usize])>>;

#[derive(Default)]
struct BatchSlot {
    queue: Vec<usize>,
    callback: BatchCallback,
}

struct BatchInner {
    state: ScrollState,
    range: Cell<ViewRange>,
    interval: Cell<f32>,
    max: Cell<usize>,
    waited: Cell<f32>,
    slots: [RefCell<BatchSlot>; 4],
    items: RefCell<Vec<ViewTimeline>>,
    notify: RefCell<Vec<Rc<dyn Fn()>>>,
}

impl BatchInner {
    fn pending(&self) -> bool {
        self.slots
            .iter()
            .any(|slot| !slot.borrow().queue.is_empty())
    }

    fn poke(&self) {
        let notify = self.notify.borrow().clone();
        for notify in notify {
            notify();
        }
    }

    fn flush(&self) {
        let max = self.max.get();
        for slot in &self.slots {
            let (queue, taken) = {
                let mut slot = slot.borrow_mut();
                (std::mem::take(&mut slot.queue), slot.callback.take())
            };
            let Some(mut callback) = taken else {
                continue;
            };
            let chunk = if max == 0 { queue.len().max(1) } else { max };
            for group in queue.chunks(chunk) {
                callback(group);
            }
            let mut slot = slot.borrow_mut();
            if slot.callback.is_none() {
                slot.callback = Some(callback);
            }
        }
    }
}

/// Many widgets watched as one: those that cross at about the same time are
/// reported together, by index, so they can be animated as a group.
#[derive(Clone)]
pub struct ScrollBatch(Rc<BatchInner>);

impl std::fmt::Debug for ScrollBatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScrollBatch")
            .field("items", &self.0.items.borrow().len())
            .finish_non_exhaustive()
    }
}

impl ScrollBatch {
    /// An empty batch over [`ViewRange::Cover`].
    pub fn new(state: &ScrollState) -> Self {
        Self(Rc::new(BatchInner {
            state: state.clone(),
            range: Cell::new(ViewRange::Cover),
            interval: Cell::new(0.1),
            max: Cell::new(0),
            waited: Cell::new(0.0),
            slots: std::array::from_fn(|_| RefCell::default()),
            items: RefCell::default(),
            notify: RefCell::default(),
        }))
    }

    /// Seconds to collect crossings before reporting them (builder).
    #[must_use]
    pub fn with_interval(self, seconds: f32) -> Self {
        self.0.interval.set(seconds.max(0.0));
        self
    }

    /// Largest group reported at once; 0 means no limit (builder).
    #[must_use]
    pub fn with_max(self, max: usize) -> Self {
        self.0.max.set(max);
        self
    }

    /// The part of each widget's trip that counts (builder).
    #[must_use]
    pub fn with_view_range(self, range: ViewRange) -> Self {
        self.0.range.set(range);
        self
    }

    fn set_callback(self, slot: usize, callback: impl FnMut(&[usize]) + 'static) -> Self {
        if let Some(slot) = self.0.slots.get(slot) {
            slot.borrow_mut().callback = Some(Box::new(callback));
        }
        self
    }

    /// Reports the widgets that entered, scrolling forward (builder).
    #[must_use]
    pub fn with_on_enter(self, callback: impl FnMut(&[usize]) + 'static) -> Self {
        self.set_callback(0, callback)
    }

    /// Reports the widgets that left, scrolling forward (builder).
    #[must_use]
    pub fn with_on_leave(self, callback: impl FnMut(&[usize]) + 'static) -> Self {
        self.set_callback(1, callback)
    }

    /// Reports the widgets that came back, scrolling backward (builder).
    #[must_use]
    pub fn with_on_enter_back(self, callback: impl FnMut(&[usize]) + 'static) -> Self {
        self.set_callback(2, callback)
    }

    /// Reports the widgets that left, scrolling backward (builder).
    #[must_use]
    pub fn with_on_leave_back(self, callback: impl FnMut(&[usize]) + 'static) -> Self {
        self.set_callback(3, callback)
    }

    /// Watches `target` and returns the index it is reported with.
    pub fn add(&self, target: WidgetId) -> usize {
        let index = self.0.items.borrow().len();
        let queue = |slot: usize| {
            let inner = Rc::downgrade(&self.0);
            move || {
                if let Some(inner) = inner.upgrade() {
                    if let Some(slot) = inner.slots.get(slot) {
                        slot.borrow_mut().queue.push(index);
                    }
                    inner.poke();
                }
            }
        };
        let timeline = ViewTimeline::new(&self.0.state)
            .with_target(target)
            .with_view_range(self.0.range.get())
            .with_on_enter(queue(0))
            .with_on_leave(queue(1))
            .with_on_enter_back(queue(2))
            .with_on_leave_back(queue(3));
        self.0.items.borrow_mut().push(timeline);
        index
    }
}

impl Playable for ScrollBatch {
    fn tick(&mut self, dt: f32) -> bool {
        let items = self.0.items.borrow().clone();
        for item in &items {
            ScrollTimeline::tick(item, dt);
        }
        if !self.0.pending() {
            self.0.waited.set(0.0);
            return false;
        }
        let waited = self.0.waited.get() + dt.max(0.0);
        if waited >= self.0.interval.get() {
            self.0.waited.set(0.0);
            self.0.flush();
            return false;
        }
        self.0.waited.set(waited);
        true
    }
    fn is_active(&self) -> bool {
        self.0.pending()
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
    fn render_at(&mut self, _time: f64, _events: bool) {}
    fn apply_defaults(&mut self, _defaults: &TimelineDefaults) {}
    fn kill_all(&mut self) {
        for item in self.0.items.borrow().iter() {
            item.kill();
        }
    }
    fn revert_all(&mut self) {
        for item in self.0.items.borrow().iter() {
            item.revert();
        }
    }
}

impl ScrollDriven for ScrollBatch {
    fn set_notify(&self, notify: Rc<dyn Fn()>) {
        self.0.notify.borrow_mut().push(notify);
    }
}

/// Holds its content in place for the length of a timeline's range.
///
/// It takes up the content's size plus that length, all the time, so what comes
/// after it sits at the same place before, during and after the pin. The pin
/// itself only moves at paint time.
#[derive(Debug)]
pub struct Md3ScrollPin {
    container: FlexContainer,
    timeline: ScrollTimeline,
    spacing: Rc<Cell<f32>>,
    reserve: Rc<Cell<bool>>,
    retained: Retained,
}

impl Md3ScrollPin {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(timeline: ScrollTimeline, content: impl Widget + 'static) -> Self {
        let props = MotionProps::new();
        let retained = Retained::new();
        let spacing = Rc::new(Cell::new(0.0));
        *timeline.0.pin.borrow_mut() = Some(PinLink {
            props: props.clone(),
            flags: retained.handle(),
            spacing: spacing.clone(),
        });
        let container = FlexContainer::col().with_child(Md3Animated::new(props, content));
        Self {
            container,
            timeline,
            spacing,
            reserve: Rc::new(Cell::new(true)),
            retained,
        }
    }

    /// Whether to keep the room for the pin, on by default. Without it, what
    /// comes after slides under the pinned widget (builder).
    #[must_use]
    pub fn with_spacing(self, reserve: bool) -> Self {
        self.reserve.set(reserve);
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        self
    }
}

// The pin is its container's node; everything not written here is
// forwarded to it (`delegate_widget!`).
impl Widget for Md3ScrollPin {
    iron_engine_core::delegate_widget! {
        container;
        fn dirty_flags(&self) -> Option<&DirtyFlags> {
            Some(self.retained.flags())
        }
        fn retained_layout(&self) -> bool {
            true
        }
        fn layout_clean(&self) -> bool {
            self.retained.is_clean() && self.container.layout_clean()
        }
        fn tick_idle(&self) -> bool {
            !self.timeline.0.is_active()
                && !self.timeline.0.unevaluated.get()
                && !self.retained.flags().needs_tick()
                && self.container.tick_idle()
        }
        /// It paints nothing of its own (`render` is empty).
        fn retains_paint(&self) -> bool {
            true
        }
        fn set_wakeup_notifier(&mut self, wake: HostWake) {
            let host = wake.clone();
            self.timeline.set_notify(Rc::new(move || host()));
            self.container.set_wakeup_notifier(wake);
        }
        fn paints_self(&self) -> bool {
            false
        }
        fn is_hit_testable(&self) -> bool {
            false
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            let spacing = if self.reserve.get() {
                self.spacing.get()
            } else {
                0.0
            };
            let (bottom, right) = match self.timeline.0.axis.get() {
                ScrollAxis::Vertical => (spacing, 0.0),
                ScrollAxis::Horizontal => (0.0, spacing),
            };
            let (bottom, right) = (CssValue::Dp(bottom), CssValue::Dp(right));
            if self.container.style.padding_bottom != bottom
                || self.container.style.padding_right != right
            {
                self.container.style.padding_bottom = bottom;
                self.container.style.padding_right = right;
                self.container.mark_dirty(Dirty::LAYOUT);
            }
            let node = self.container.laid_out(engine, ctx);
            self.retained.flags().clear(Dirty::LAYOUT);
            node
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &ThemeManager,
            _: &mut Vec<GpuPrimitiveInstance>,
        ) {
        }
        fn tick(&mut self, dt: f32) -> bool {
            let own = self.timeline.0.tick(dt);
            self.container.tick(dt) || own
        }
    }
}

/// Debug lines for a timeline: green where the range starts, red where it
/// ends. Place it over the scroll view, covering the same area. For
/// development; do not ship it.
#[derive(Debug)]
pub struct Md3ScrollMarkers {
    id: WidgetId,
    style: FlexDivStyle,
    timeline: ScrollTimeline,
}

impl Md3ScrollMarkers {
    /// Marks the range of `timeline`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(timeline: &ScrollTimeline) -> Self {
        Self {
            id: WidgetId::next(),
            style: FlexDivStyle::default()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
            timeline: timeline.clone(),
        }
    }
}

impl Widget for Md3ScrollMarkers {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn retains_paint(&self) -> bool {
        false
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        engine
            .create_flex_node(&self.style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node())
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        &[]
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut []
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        _: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let vertical = self.timeline.0.axis.get() == ScrollAxis::Vertical;
        for marker in self.timeline.markers() {
            let color = if marker.label == "start" {
                [0.1, 0.7, 0.2, 1.0]
            } else {
                [0.8, 0.1, 0.1, 1.0]
            };
            let bounds = if vertical {
                [rect.x, rect.y + marker.position, rect.width, 1.0]
            } else {
                [rect.x + marker.position, rect.y, 1.0, rect.height]
            };
            out.push(GpuPrimitiveInstance {
                bounds,
                clip_bounds: [clip.x, clip.y, clip.width, clip.height],
                bg_color: color,
                ..GpuPrimitiveInstance::default()
            });
        }
    }
}
