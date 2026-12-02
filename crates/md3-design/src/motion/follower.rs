//! A value that chases a target that changes every frame.

use super::ease::Ease;
use super::interpolate::Interpolate;
use super::playhead::seconds;
use super::timeline::{root_step, Playable, TimelineDefaults};
use std::cell::RefCell;
use std::rc::Rc;

type Sink<T> = Box<dyn FnMut(&T)>;

struct State<T> {
    value: T,
    start: T,
    target: T,
    origin: T,
    elapsed: f64,
    duration: f64,
    ease: Ease,
    reduced: bool,
    notify: Option<Rc<dyn Fn()>>,
}

/// Follows a value that keeps changing, such as the pointer. Each
/// [`set_target`](Self::set_target) restarts the same short glide from wherever
/// the value is now, so it never jumps and never builds up animations.
///
/// Clones are handles to the same follower. Tick it once per frame, or give it
/// to a `MotionScope`, which does it for you.
///
/// ```
/// use md3_design::motion::{Ease, Follower};
///
/// let follower = Follower::new(0.0f32, 1.0, Ease::linear());
/// follower.set_target(10.0);
/// assert!(follower.tick(0.5));
/// assert_eq!(follower.value(), 5.0);
/// ```
pub struct Follower<T: Interpolate> {
    state: Rc<RefCell<State<T>>>,
    sink: Rc<RefCell<Option<Sink<T>>>>,
}

impl<T: Interpolate> Clone for Follower<T> {
    fn clone(&self) -> Self {
        Self {
            state: self.state.clone(),
            sink: self.sink.clone(),
        }
    }
}

impl<T: Interpolate> std::fmt::Debug for Follower<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Follower").finish_non_exhaustive()
    }
}

impl<T: Interpolate> Follower<T> {
    /// Starts resting at `current`; each new target takes `duration` seconds.
    pub fn new(current: T, duration: f32, ease: Ease) -> Self {
        let duration = seconds(duration);
        Self {
            state: Rc::new(RefCell::new(State {
                value: current.clone(),
                start: current.clone(),
                target: current.clone(),
                origin: current,
                elapsed: duration,
                duration,
                ease,
                reduced: false,
                notify: None,
            })),
            sink: Rc::new(RefCell::new(None)),
        }
    }

    /// Where the value goes: `sink` receives every new value.
    #[must_use]
    pub fn with_target(self, sink: impl FnMut(&T) + 'static) -> Self {
        *self.sink.borrow_mut() = Some(Box::new(sink));
        self
    }

    /// Called when a new target arrives, so whoever ticks this can wake up.
    pub fn set_notify(&self, notify: impl Fn() + 'static) {
        self.state.borrow_mut().notify = Some(Rc::new(notify));
    }

    /// The current value.
    pub fn value(&self) -> T {
        self.state.borrow().value.clone()
    }

    /// Whether the user asked for reduced motion: targets are reached at once.
    pub fn set_reduced_motion(&self, reduced: bool) {
        self.state.borrow_mut().reduced = reduced;
    }

    /// Glides to `target` from where the value is now.
    pub fn set_target(&self, target: T) {
        let (notify, jumped) = {
            let mut state = self.state.borrow_mut();
            state.start = state.value.clone();
            state.target = target.clone();
            state.elapsed = 0.0;
            let jumped = state.reduced;
            if jumped {
                state.value = target;
                state.elapsed = state.duration;
            }
            (state.notify.clone(), jumped)
        };
        if jumped {
            self.publish();
        }
        if let Some(notify) = notify {
            notify();
        }
    }

    /// Advances by `dt` seconds and returns whether more frames are needed.
    pub fn tick(&self, dt: f32) -> bool {
        let active = {
            let mut state = self.state.borrow_mut();
            if state.elapsed >= state.duration {
                return false;
            }
            state.elapsed = (state.elapsed + root_step(dt)).min(state.duration);
            let t = if state.duration > 0.0 {
                (state.elapsed / state.duration) as f32
            } else {
                1.0
            };
            state.value = if t >= 1.0 {
                state.target.clone()
            } else {
                state.start.interpolate(&state.target, state.ease.sample(t))
            };
            state.elapsed < state.duration
        };
        self.publish();
        active
    }

    /// Stops where it is.
    pub fn stop(&self) {
        let mut state = self.state.borrow_mut();
        state.elapsed = state.duration;
    }

    /// Stops and returns to the value it was created with.
    pub fn revert(&self) {
        {
            let mut state = self.state.borrow_mut();
            state.value = state.origin.clone();
            state.elapsed = state.duration;
        }
        self.publish();
    }

    fn publish(&self) {
        let value = self.value();
        // Taken out while it runs: a sink may set a new target.
        let sink = self.sink.borrow_mut().take();
        if let Some(mut sink) = sink {
            sink(&value);
            let mut slot = self.sink.borrow_mut();
            if slot.is_none() {
                *slot = Some(sink);
            }
        }
    }
}

impl<T: Interpolate + 'static> Playable for Follower<T> {
    fn tick(&mut self, dt: f32) -> bool {
        Follower::tick(self, dt)
    }
    fn is_active(&self) -> bool {
        let state = self.state.borrow();
        state.elapsed < state.duration
    }
    fn delay(&self) -> f64 {
        0.0
    }
    fn total_seconds(&self) -> f64 {
        self.state.borrow().duration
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
        self.stop();
    }
    fn revert_all(&mut self) {
        self.revert();
    }
    fn apply_reduced_motion(&mut self, reduced: bool) {
        self.set_reduced_motion(reduced);
    }
}
