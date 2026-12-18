//! # Interaction events shared by every interactive component
//!
//! One implementation of the events a component reports besides its own
//! activation: hover, focus and press changes, long press, double click and
//! press-and-hold repeat, plus the same state published as signals
//! ([`InteractionSignals`]).
//!
//! A component keeps an [`InteractionEvents`] (one pointer, empty until a
//! builder sets something) and calls it from four places:
//!
//! ```ignore
//! fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
//!     if self.interaction.intercepts(event) {
//!         return EventResponse::Consumed;
//!     }
//!     let response = self.handle_own_event(event, rect);
//!     let state = InteractionSnapshot::new(self.hovered, self.pressed, self.focused);
//!     if self.interaction.observe(event, state, self.disabled, Some(self.retained.flags())) {
//!         // a component with `with_repeat`: activate again (the repeat of a held key)
//!     }
//!     response
//! }
//! fn tick(&mut self, dt: f32) -> bool {
//!     let hold = self.interaction.tick(self.disabled);
//!     if hold.repeat {
//!         // a component with `with_repeat`: activate again
//!     }
//!     // ... the component's own tick ...
//!     own || hold.waiting
//! }
//! fn tick_idle(&self) -> bool {
//!     !self.retained.flags().needs_tick() && self.interaction.is_idle()
//! }
//! fn set_wakeup_notifier(&mut self, wake: HostWake) {
//!     self.interaction.set_wake(&wake);
//! }
//! ```
//!
//! `tick` is also where a component disabled outside an event (a setter, a
//! bound source) tells its callbacks and signals that everything is `false`:
//! the change of `disabled` marks the component, the mark brings the tick.
//! A component that applies a bound `disabled` in its own tick and asks for
//! no further frame calls `self.interaction.tick` after that, so the same
//! frame reports it.
//!
//! The builders come from [`interaction_event_builders!`](crate::interaction_event_builders),
//! so every component has the same names, docs and signatures.
//!
//! A long press and a repeat wait on the conductor's clock: a timer wakes the
//! host at the deadline and `tick` reads the clock again, so nothing runs
//! while the press is held still. Without a host timer (headless use) `tick`
//! answers that it is waiting and the host polls it.

use std::rc::Rc;
use std::time::Duration;

use iron_engine_core::core::conductor::{current_main_handle, Clock, TaskHandle};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags};
use iron_engine_core::core::graph::{self, Owner, Signal};
use iron_engine_core::core::prop::HostWake;
use iron_engine_core::js::events::{pointer_is_touch, DomEvent, DomEventKind};

use crate::widget_kit::expressive_support::is_activation_repeat;

/// The delays and distances of the hold gestures, in one place. They are
/// thresholds of gesture recognition, not animation: no motion token and no
/// duration scale of the theme changes them. An application that wants
/// others hands them to [`InteractionEvents::set_timing`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HoldTiming {
    /// How long a press stays still before it is a long press.
    pub long_press: Duration,
    /// How long a press is held before the first repeated activation.
    pub repeat_delay: Duration,
    /// Time between two repeated activations.
    pub repeat_interval: Duration,
    /// How far (dp) a mouse or pen moves before the hold is given up.
    pub pointer_slop: f32,
    /// How far (dp) a finger moves before the hold is given up.
    pub touch_slop: f32,
}

impl HoldTiming {
    /// 500 ms long press, 400 ms before the first repeat, 60 ms between
    /// repeats; a hold ends after 4 dp of mouse travel or 10 dp of a finger.
    pub const DEFAULT: Self = Self {
        long_press: Duration::from_millis(500),
        repeat_delay: Duration::from_millis(400),
        repeat_interval: Duration::from_millis(60),
        pointer_slop: 4.0,
        touch_slop: 10.0,
    };

    /// The travel that ends a hold for the pointer of the current event.
    pub fn slop(&self) -> f32 {
        if pointer_is_touch() {
            self.touch_slop
        } else {
            self.pointer_slop
        }
    }
}

impl Default for HoldTiming {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// What [`HoldTimer::poll`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldPoll {
    /// Nothing is waiting.
    Idle,
    /// The deadline is ahead. `needs_tick` is `true` when no host timer
    /// could be armed, so the host has to keep ticking the widget.
    Waiting {
        /// No host timer wakes the widget: it must be ticked again.
        needs_tick: bool,
    },
    /// The deadline passed; the timer is idle again.
    Due,
}

/// A deadline waiting for its delay.
#[derive(Debug)]
struct Deadline {
    /// Clock reading the delay counts from.
    since: Duration,
    delay: Duration,
    /// Conductor timer that wakes the host at the deadline; `None` when no
    /// host could arm one (then `tick` polls the clock).
    timer: Option<TaskHandle>,
}

/// One deadline on the conductor's clock: the timer every hold gesture
/// counts with. The host sleeps through the delay; a conductor timer wakes
/// it and the owner's `tick` calls [`poll`](Self::poll), which reads the
/// clock again.
///
/// Cloning yields an idle timer: a deadline belongs to the press that
/// started it.
#[derive(Debug, Default)]
pub struct HoldTimer {
    deadline: Option<Deadline>,
}

impl Clone for HoldTimer {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl HoldTimer {
    /// An idle timer.
    pub const fn new() -> Self {
        Self { deadline: None }
    }

    /// Starts (or restarts) the wait: due `delay` from now. With `wake` and
    /// a host, a conductor timer wakes the host at the deadline; the owner
    /// must not be idle meanwhile (see [`is_pending`](Self::is_pending)).
    pub fn arm(&mut self, delay: Duration, wake: Option<&HostWake>) {
        // Read first, so the timer can never fire before `since + delay`.
        self.arm_from(Clock::current().now(), delay, wake);
    }

    /// Like [`arm`](Self::arm), counting from the clock reading `since`
    /// (the previous deadline, so a cadence does not drift).
    fn arm_from(&mut self, since: Duration, delay: Duration, wake: Option<&HostWake>) {
        let left = (since + delay).saturating_sub(Clock::current().now());
        let timer = match (current_main_handle(), wake.cloned()) {
            (Some(handle), Some(wake)) => handle.run_after(left, move |_| wake()).ok(),
            _ => None,
        };
        self.deadline = Some(Deadline {
            since,
            delay,
            timer,
        });
    }

    /// Gives the wait up.
    pub fn cancel(&mut self) {
        self.deadline = None;
    }

    /// A deadline is waiting; the owner is not idle while this holds
    /// (`tick_idle`), or the timer's wake would find nobody to tick.
    pub fn is_pending(&self) -> bool {
        self.deadline.is_some()
    }

    /// Reads the clock: [`HoldPoll::Due`] once, when the delay has passed.
    pub fn poll(&mut self) -> HoldPoll {
        let Some(deadline) = &self.deadline else {
            return HoldPoll::Idle;
        };
        if Clock::current().now().saturating_sub(deadline.since) < deadline.delay {
            return HoldPoll::Waiting {
                needs_tick: deadline.timer.is_none(),
            };
        }
        self.deadline = None;
        HoldPoll::Due
    }

    /// A deadline is waiting with no host timer to wake the owner.
    fn needs_polling(&self) -> bool {
        self.deadline.as_ref().is_some_and(|d| d.timer.is_none())
    }

    /// The clock reading of the pending deadline.
    fn due_at(&self) -> Option<Duration> {
        self.deadline.as_ref().map(|d| d.since + d.delay)
    }
}

/// What [`InteractionEvents::tick`] found for the hold in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HoldTick {
    /// A repeat is due: the component activates again now.
    pub repeat: bool,
    /// No host timer wakes the component: its `tick` answers `true`, so it
    /// is ticked again.
    pub waiting: bool,
}

impl HoldTick {
    /// Nothing due, nothing waiting.
    pub const IDLE: Self = Self {
        repeat: false,
        waiting: false,
    };
}

/// Hovered, pressed and focused at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InteractionSnapshot {
    /// The pointer is over the component.
    pub hovered: bool,
    /// The component is being pressed.
    pub pressed: bool,
    /// The component has the keyboard focus.
    pub focused: bool,
}

impl InteractionSnapshot {
    /// The three states, in the order hovered, pressed, focused.
    pub const fn new(hovered: bool, pressed: bool, focused: bool) -> Self {
        Self {
            hovered,
            pressed,
            focused,
        }
    }
}

/// The interaction state of a component as signals, to bind anything to it
/// (`Prop::derived`, `Computed`, a label, a color).
///
/// The handle is `Copy`. The signals belong to the [`Owner`] current when it
/// was created (or the one given to [`new_in`](Self::new_in)) and die with
/// it; outside any owner, call [`dispose`](Self::dispose) when the state is
/// no longer shown.
///
/// ```
/// use iron_controls::widget_kit::interaction_events::InteractionSignals;
/// use iron_engine_core::core::graph::Owner;
/// use iron_engine_core::core::prop::Prop;
///
/// let owner = Owner::new();
/// let state = InteractionSignals::new_in(&owner);
/// let label = Prop::derived(move || {
///     if state.hovered.get() { "Release to drop" } else { "Drag here" }.to_owned()
/// });
/// assert_eq!(label.get(), "Drag here");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InteractionSignals {
    /// The pointer is over the component.
    pub hovered: Signal<bool>,
    /// The component is being pressed.
    pub pressed: Signal<bool>,
    /// The component (or, for a wrapper, something inside it) has the focus.
    pub focused: Signal<bool>,
}

impl InteractionSignals {
    /// Three `false` signals owned by the current [`Owner`] (root signals
    /// when none is current).
    #[track_caller]
    pub fn new() -> Self {
        Self {
            hovered: Signal::new(false),
            pressed: Signal::new(false),
            focused: Signal::new(false),
        }
    }

    /// Three `false` signals owned by `owner`: they are disposed with it.
    #[track_caller]
    pub fn new_in(owner: &Owner) -> Self {
        Self {
            hovered: Signal::new_in(owner, false),
            pressed: Signal::new_in(owner, false),
            focused: Signal::new_in(owner, false),
        }
    }

    /// Frees the three signals now; every copy of the handle becomes dead.
    pub fn dispose(self) {
        self.hovered.dispose();
        self.pressed.dispose();
        self.focused.dispose();
    }

    /// The three states now (a tracked read of each signal).
    pub fn snapshot(&self) -> InteractionSnapshot {
        InteractionSnapshot::new(self.hovered.get(), self.pressed.get(), self.focused.get())
    }

    /// Writes `state`, notifying only the signals that changed. Signals
    /// already disposed are skipped.
    pub fn publish(&self, state: InteractionSnapshot) {
        for (signal, value) in [
            (self.hovered, state.hovered),
            (self.pressed, state.pressed),
            (self.focused, state.focused),
        ] {
            if signal.is_alive() {
                signal.set_if_changed(value);
            }
        }
    }

    /// Writes `false` to each state that is `true` in `state`: what a
    /// component that goes away takes back. The states it did not hold are
    /// left to whoever else publishes to these signals.
    fn retract(&self, state: InteractionSnapshot) {
        for (signal, held) in [
            (self.hovered, state.hovered),
            (self.pressed, state.pressed),
            (self.focused, state.focused),
        ] {
            if held && signal.is_alive() {
                signal.set_if_changed(false);
            }
        }
    }
}

impl Default for InteractionSignals {
    #[track_caller]
    fn default() -> Self {
        Self::new()
    }
}

/// What the held press is waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Hold {
    /// No press is being timed.
    #[default]
    None,
    /// Still, until it is a long press.
    LongPress,
    /// Held, repeating the activation.
    Repeat,
}

/// The callbacks, the signals and the hold in progress.
#[derive(Default)]
struct Inner {
    on_hover: Option<Rc<dyn Fn(bool)>>,
    on_focus_change: Option<Rc<dyn Fn(bool)>>,
    on_press_change: Option<Rc<dyn Fn(bool)>>,
    on_long_press: Option<Rc<dyn Fn()>>,
    on_double_click: Option<Rc<dyn Fn()>>,
    signals: Option<InteractionSignals>,
    /// Holding the control activates it again and again.
    repeat: bool,
    timing: HoldTiming,
    /// The state the callbacks and the signals were last told.
    seen: InteractionSnapshot,
    hold: Hold,
    timer: HoldTimer,
    /// Where the timed press started.
    origin: (f32, f32),
    /// The hold in progress already fired (a long press, or a repeat): its
    /// release is not a click.
    fired: bool,
    /// The click that follows the release just seen is dropped.
    drop_click: bool,
    wake: Option<HostWake>,
}

impl Drop for Inner {
    /// The signals belong to the app and outlive the component: one that
    /// goes away while hovered, pressed or focused takes that state back.
    /// A copy that reported nothing writes nothing. The callbacks are not
    /// called: they may hold what is being dropped.
    fn drop(&mut self) {
        if self.seen == InteractionSnapshot::default() {
            return;
        }
        if let Some(signals) = self.signals {
            if graph::is_reachable() {
                signals.retract(self.seen);
            }
        }
    }
}

impl Inner {
    fn end_hold(&mut self) {
        self.hold = Hold::None;
        self.timer.cancel();
    }

    /// Tells the callbacks and the signals what changed since `seen`.
    fn report(&mut self, now: InteractionSnapshot) {
        let before = std::mem::replace(&mut self.seen, now);
        if before == now {
            return;
        }
        if let Some(signals) = &self.signals {
            signals.publish(now);
        }
        for (callback, was, is) in [
            (&self.on_hover, before.hovered, now.hovered),
            (&self.on_press_change, before.pressed, now.pressed),
            (&self.on_focus_change, before.focused, now.focused),
        ] {
            if let (Some(callback), true) = (callback, was != is) {
                callback(is);
            }
        }
    }

    fn observe(
        &mut self,
        event: &DomEvent,
        state: InteractionSnapshot,
        disabled: bool,
        flags: Option<&DirtyFlags>,
    ) -> bool {
        let now = if disabled {
            InteractionSnapshot::default()
        } else {
            state
        };
        let pressed_before = self.seen.pressed;
        match event.kind {
            DomEventKind::PointerDown { button: 0, .. } if now.pressed && !pressed_before => {
                self.fired = false;
                self.hold = if self.repeat {
                    Hold::Repeat
                } else if self.on_long_press.is_some() {
                    Hold::LongPress
                } else {
                    Hold::None
                };
                let delay = match self.hold {
                    Hold::None => None,
                    Hold::LongPress => Some(self.timing.long_press),
                    Hold::Repeat => Some(self.timing.repeat_delay),
                };
                if let Some(delay) = delay {
                    self.origin = (event.client_x, event.client_y);
                    self.timer.arm(delay, self.wake.as_ref());
                    // The wait is read in `tick`.
                    if let Some(flags) = flags {
                        flags.mark(Dirty::TICK);
                    }
                }
            }
            DomEventKind::PointerMove { .. } if self.hold != Hold::None => {
                let (dx, dy) = (
                    event.client_x - self.origin.0,
                    event.client_y - self.origin.1,
                );
                if dx.hypot(dy) >= self.timing.slop() {
                    self.end_hold();
                }
            }
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel | DomEventKind::Blur => {
                self.end_hold();
            }
            DomEventKind::DoubleClick if !disabled => {
                if let Some(callback) = &self.on_double_click {
                    callback();
                }
            }
            _ => {}
        }
        if !now.pressed {
            self.end_hold();
        }
        self.report(now);
        // The system's repeat of a held Enter or Space.
        self.repeat && !disabled && is_activation_repeat(event)
    }

    fn tick(&mut self, disabled: bool) -> HoldTick {
        if disabled {
            // Disabled outside an event: nothing is hovered, pressed or
            // focused any more, and no hold goes on.
            self.end_hold();
            self.report(InteractionSnapshot::default());
            return HoldTick::IDLE;
        }
        if self.hold == Hold::None {
            return HoldTick::IDLE;
        }
        let due_at = self.timer.due_at();
        match self.timer.poll() {
            HoldPoll::Idle => {
                self.hold = Hold::None;
                HoldTick::IDLE
            }
            HoldPoll::Waiting { needs_tick } => HoldTick {
                repeat: false,
                waiting: needs_tick,
            },
            HoldPoll::Due => {
                self.fired = true;
                match self.hold {
                    Hold::LongPress => {
                        self.hold = Hold::None;
                        if let Some(callback) = &self.on_long_press {
                            crate::widget_kit::feedback::long_press();
                            callback();
                        }
                        HoldTick::IDLE
                    }
                    Hold::Repeat => {
                        // The next one counts from this deadline, so the
                        // cadence does not drift; after a stall the missed
                        // ones are skipped.
                        let now = Clock::current().now();
                        let mut since = due_at.unwrap_or(now);
                        if now.saturating_sub(since) >= self.timing.repeat_interval {
                            since = now;
                        }
                        self.timer
                            .arm_from(since, self.timing.repeat_interval, self.wake.as_ref());
                        HoldTick {
                            repeat: true,
                            waiting: self.timer.needs_polling(),
                        }
                    }
                    Hold::None => HoldTick::IDLE,
                }
            }
        }
    }
}

/// The interaction events of one component: the optional callbacks, the
/// signals and the hold timer. Empty (one null pointer, no allocation, no
/// timer, no frame asked) until a builder sets something.
///
/// Cloning keeps the callbacks, the signals and the options, and starts
/// with no state and no hold in progress. Two values always compare equal:
/// callbacks are not widget state.
///
/// Dropping it while a state is reported `true` writes `false` to that
/// state's signal, so signals the app keeps never show a component that is
/// gone as hovered, pressed or focused.
#[derive(Default)]
pub struct InteractionEvents(Option<Box<Inner>>);

impl Clone for InteractionEvents {
    fn clone(&self) -> Self {
        Self(self.0.as_deref().map(|inner| {
            let mut copy = Box::<Inner>::default();
            copy.on_hover.clone_from(&inner.on_hover);
            copy.on_focus_change.clone_from(&inner.on_focus_change);
            copy.on_press_change.clone_from(&inner.on_press_change);
            copy.on_long_press.clone_from(&inner.on_long_press);
            copy.on_double_click.clone_from(&inner.on_double_click);
            copy.signals = inner.signals;
            copy.repeat = inner.repeat;
            copy.timing = inner.timing;
            copy
        }))
    }
}

impl PartialEq for InteractionEvents {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for InteractionEvents {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = f.debug_struct("InteractionEvents");
        if let Some(inner) = self.0.as_deref() {
            out.field("on_hover", &inner.on_hover.is_some())
                .field("on_focus_change", &inner.on_focus_change.is_some())
                .field("on_press_change", &inner.on_press_change.is_some())
                .field("on_long_press", &inner.on_long_press.is_some())
                .field("on_double_click", &inner.on_double_click.is_some())
                .field("signals", &inner.signals.is_some())
                .field("repeat", &inner.repeat)
                .field("seen", &inner.seen)
                .field("hold", &inner.hold);
        }
        out.finish()
    }
}

impl InteractionEvents {
    /// No callback, no signal, no repeat.
    pub const NONE: Self = Self(None);

    fn inner(&mut self) -> &mut Inner {
        self.0.get_or_insert_with(Box::default)
    }

    /// Something was set: a callback, signals or the repeat.
    pub fn is_set(&self) -> bool {
        self.0.is_some()
    }

    /// Called with `true` when the pointer comes over the component and
    /// `false` when it leaves.
    pub fn set_on_hover(&mut self, callback: impl Fn(bool) + 'static) {
        self.inner().on_hover = Some(Rc::new(callback));
    }

    /// Called with `true` when the component takes the focus and `false`
    /// when it loses it.
    pub fn set_on_focus_change(&mut self, callback: impl Fn(bool) + 'static) {
        self.inner().on_focus_change = Some(Rc::new(callback));
    }

    /// Called with `true` when a press starts and `false` when it ends.
    pub fn set_on_press_change(&mut self, callback: impl Fn(bool) + 'static) {
        self.inner().on_press_change = Some(Rc::new(callback));
    }

    /// Called once when a press stays still for the long-press delay.
    pub fn set_on_long_press(&mut self, callback: impl Fn() + 'static) {
        self.inner().on_long_press = Some(Rc::new(callback));
    }

    /// Called on a double click.
    pub fn set_on_double_click(&mut self, callback: impl Fn() + 'static) {
        self.inner().on_double_click = Some(Rc::new(callback));
    }

    /// Publishes the state to `signals` from now on, starting with the
    /// state already seen.
    pub fn set_signals(&mut self, signals: InteractionSignals) {
        let inner = self.inner();
        signals.publish(inner.seen);
        inner.signals = Some(signals);
    }

    /// The signals the state is published to.
    pub fn signals(&self) -> Option<InteractionSignals> {
        self.0.as_deref().and_then(|inner| inner.signals)
    }

    /// Holding the control activates it again after
    /// [`HoldTiming::repeat_delay`] and then every
    /// [`HoldTiming::repeat_interval`]. `false` with nothing else set keeps
    /// the value empty.
    pub fn set_repeat(&mut self, repeat: bool) {
        if repeat || self.0.is_some() {
            self.inner().repeat = repeat;
        }
    }

    /// Holding the control repeats its activation.
    pub fn repeats(&self) -> bool {
        self.0.as_deref().is_some_and(|inner| inner.repeat)
    }

    /// Replaces the delays of the hold gestures ([`HoldTiming::DEFAULT`]
    /// until then). Nothing is stored while the value is empty.
    pub fn set_timing(&mut self, timing: HoldTiming) {
        if let Some(inner) = self.0.as_deref_mut() {
            inner.timing = timing;
        }
    }

    /// The state the callbacks and the signals were last told.
    pub fn seen(&self) -> InteractionSnapshot {
        self.0
            .as_deref()
            .map(|inner| inner.seen)
            .unwrap_or_default()
    }

    /// Call first in `handle_event`: `true` when the component must not see
    /// `event`, and answers `Consumed` in its place. That is the click of
    /// the release that ended a long press or a repeated hold. Only the
    /// release of the primary button ends the hold: another button pressed
    /// and released meanwhile changes nothing.
    #[inline]
    pub fn intercepts(&mut self, event: &DomEvent) -> bool {
        let Some(inner) = self.0.as_deref_mut() else {
            return false;
        };
        match event.kind {
            DomEventKind::Click => std::mem::take(&mut inner.drop_click),
            DomEventKind::PointerUp { button: 0, .. } => {
                inner.drop_click = std::mem::take(&mut inner.fired);
                false
            }
            _ => {
                inner.drop_click = false;
                false
            }
        }
    }

    /// Call in `handle_event` after the component updated its own state:
    /// `state` is that state after `event`. Reports each change once to the
    /// callbacks and the signals, starts and ends the hold (marking
    /// `flags` for a tick when it starts) and reports a double click. A
    /// disabled component reports everything `false`.
    ///
    /// Returns `true` when the component must activate again: the event is
    /// the system's repeat of a held Enter or Space and the component
    /// repeats ([`set_repeat`](Self::set_repeat)).
    #[inline]
    pub fn observe(
        &mut self,
        event: &DomEvent,
        state: InteractionSnapshot,
        disabled: bool,
        flags: Option<&DirtyFlags>,
    ) -> bool {
        match self.0.as_deref_mut() {
            Some(inner) => inner.observe(event, state, disabled, flags),
            None => false,
        }
    }

    /// Reports a state that changed outside an event (a component whose
    /// state is cleared by its own `tick`, a wrapper settling a deferred
    /// leave). Does not start a hold; a state without a press ends it.
    #[inline]
    pub fn sync(&mut self, state: InteractionSnapshot) {
        if let Some(inner) = self.0.as_deref_mut() {
            if !state.pressed {
                inner.end_hold();
            }
            inner.report(state);
        }
    }

    /// Call in `tick`: reads the clock for the hold in progress. Fires the
    /// long press when it is due, and says when a repeat is due (once per
    /// call). A disabled component gives the hold up and reports everything
    /// `false`, which is how a component disabled by a setter or a bound
    /// source (no event passes through [`observe`](Self::observe)) tells
    /// its callbacks and signals.
    #[inline]
    pub fn tick(&mut self, disabled: bool) -> HoldTick {
        match self.0.as_deref_mut() {
            Some(inner) => inner.tick(disabled),
            None => HoldTick::IDLE,
        }
    }

    /// No hold is waiting: what the component's `tick_idle` adds to its own
    /// answer (the timer's wake must find the component to tick).
    #[inline]
    pub fn is_idle(&self) -> bool {
        self.0
            .as_deref()
            .is_none_or(|inner| inner.hold == Hold::None)
    }

    /// Call in `set_wakeup_notifier`: the handle the hold timer wakes the
    /// host with.
    #[inline]
    pub fn set_wake(&mut self, wake: &HostWake) {
        if let Some(inner) = self.0.as_deref_mut() {
            inner.wake = Some(wake.clone());
        }
    }
}

/// The retained-leaf contract ([`retained_leaf!`](iron_engine_core::retained_leaf))
/// for a component with interaction events: the same four methods, with a
/// `tick_idle` that also waits for the hold in progress.
///
/// ```ignore
/// impl Widget for Md3Foo {
///     interactive_leaf!(retained, interaction);
/// }
/// ```
#[macro_export]
macro_rules! interactive_leaf {
    ($retained:ident, $events:ident) => {
        fn dirty_flags(&self) -> Option<&::iron_engine_core::core::dirty::DirtyFlags> {
            Some(self.$retained.flags())
        }
        fn retained_layout(&self) -> bool {
            true
        }
        fn layout_clean(&self) -> bool {
            self.$retained.is_clean()
        }
        fn tick_idle(&self) -> bool {
            !self.$retained.flags().needs_tick() && self.$events.is_idle()
        }
    };
    ($retained:ident, $events:ident, fields = $key:ident) => {
        fn dirty_flags(&self) -> Option<&::iron_engine_core::core::dirty::DirtyFlags> {
            Some(self.$retained.flags())
        }
        fn retained_layout(&self) -> bool {
            true
        }
        fn layout_clean(&self) -> bool {
            self.$retained.is_clean() && self.$retained.fields_match(self.$key())
        }
        fn tick_idle(&self) -> bool {
            !self.$retained.flags().needs_tick() && self.$events.is_idle()
        }
    };
}

/// The interaction-event builders, identical in every component:
/// `with_on_hover`, `with_on_focus_change`, `with_on_press_change`,
/// `with_on_long_press`, `with_on_double_click`, `with_interaction_signals`
/// and `interaction_signals`.
///
/// - `repeat` adds `with_repeat`, for a component whose activation is an
///   action that can run again (a push button).
/// - `hover_focus` leaves out the press, long press and double click
///   builders, for a component with no pressed state of its own (a text
///   field, a select): a press there places the caret or opens the list.
/// - `delegate |this| expr` is `hover_focus` for a component that wraps one
///   that has `interaction_events()` and `interaction_events_mut()` (a text
///   field) and hands it every event: the events live in the inner
///   component. When reading and writing take different expressions, give
///   both (`delegate |this| this.host.anchor(), mut this.host.anchor_mut()`).
///
/// The component keeps an
/// [`InteractionEvents`](crate::widget_kit::interaction_events::InteractionEvents)
/// in the named field.
///
/// ```ignore
/// impl Md3Foo {
///     interaction_event_builders!(field interaction);
///     // or, for a push button:
///     interaction_event_builders!(field interaction, repeat);
///     // or, for a field:
///     interaction_event_builders!(field interaction, hover_focus);
///     // or, for a wrapper of a field:
///     interaction_event_builders!(delegate |this| this.field);
/// }
/// ```
#[macro_export]
macro_rules! interaction_event_builders {
    (field $($field:ident).+, repeat) => {
        $crate::interaction_event_builders!(field $($field).+);

        /// Press-and-hold repeat: while the control is held, its activation
        /// callback runs again after 400 ms and then every 60 ms, and the
        /// release that ends such a hold is not one more activation. The
        /// system's repeat of a held Enter or Space activates again too.
        /// A control that repeats reports no long press.
        #[must_use]
        pub fn with_repeat(mut self, repeat: bool) -> Self {
            self.$($field).+.set_repeat(repeat);
            self
        }
    };
    (field $($field:ident).+) => {
        $crate::interaction_event_builders!(field $($field).+, hover_focus);

        /// Called with `true` when a press starts on the component and with
        /// `false` when it ends (release, cancel or lost focus), once per
        /// change.
        #[must_use]
        pub fn with_on_press_change(mut self, callback: impl Fn(bool) + 'static) -> Self {
            self.$($field).+.set_on_press_change(callback);
            self
        }

        /// Called once when a press (finger, pen or mouse) stays still on
        /// the component for 500 ms. The release that follows is not a
        /// click. Moving away, a cancel, losing the focus or being disabled
        /// gives the long press up.
        #[must_use]
        pub fn with_on_long_press(mut self, callback: impl Fn() + 'static) -> Self {
            self.$($field).+.set_on_long_press(callback);
            self
        }

        /// Called on a double click, after the component handled the second
        /// click.
        #[must_use]
        pub fn with_on_double_click(mut self, callback: impl Fn() + 'static) -> Self {
            self.$($field).+.set_on_double_click(callback);
            self
        }
    };
    (field $($field:ident).+, hover_focus) => {
        $crate::interaction_event_builders!(
            @hover_focus [|this| this.$($field).+] [|this| this.$($field).+]
        );
    };
    (delegate |$t:ident| $inner:expr) => {
        $crate::interaction_event_builders!(delegate |$t| $inner, mut $inner);
    };
    (delegate |$t:ident| $inner:expr, mut $inner_mut:expr) => {
        $crate::interaction_event_builders!(
            @hover_focus [|$t| $inner.interaction_events()]
            [|$t| $inner_mut.interaction_events_mut()]
        );
    };
    (@hover_focus [|$g:ident| $get:expr] [|$s:ident| $set:expr]) => {
        /// Called with `true` when the pointer comes over the component and
        /// with `false` when it leaves, once per change.
        #[must_use]
        pub fn with_on_hover(mut self, callback: impl Fn(bool) + 'static) -> Self {
            let $s = &mut self;
            $set.set_on_hover(callback);
            self
        }

        /// Called with `true` when the component takes the keyboard focus
        /// and with `false` when it loses it, once per change.
        #[must_use]
        pub fn with_on_focus_change(mut self, callback: impl Fn(bool) + 'static) -> Self {
            let $s = &mut self;
            $set.set_on_focus_change(callback);
            self
        }

        /// Publishes hovered, pressed and focused to `signals`, so the app
        /// binds anything to the component's interaction state
        /// (`Prop::derived`, `Computed`). The signals belong to whoever
        /// created them.
        #[must_use]
        pub fn with_interaction_signals(
            mut self,
            signals: &$crate::widget_kit::interaction_events::InteractionSignals,
        ) -> Self {
            let $s = &mut self;
            $set.set_signals(*signals);
            self
        }

        /// The signals given to
        /// [`with_interaction_signals`](Self::with_interaction_signals).
        pub fn interaction_signals(
            &self,
        ) -> Option<$crate::widget_kit::interaction_events::InteractionSignals> {
            let $g = self;
            $get.signals()
        }
    };
}
