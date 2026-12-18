//! Opt-in motion trace: one record per animation step, for measuring whether
//! animations really move through intermediate frames.
//!
//! # Rules
//!
//! * **Off by default.** Every hook starts with one relaxed atomic load
//!   ([`enabled`]); while the trace is off nothing else runs and nothing is
//!   allocated.
//! * **No clock of its own.** This crate has no time source (it runs on the
//!   web too), so the host passes timestamps to [`begin_tick`] and
//!   [`mark_present`]; a step is stamped with the index of the host tick that
//!   ran it.
//! * **Bounded.** At most [`CAPACITY`] steps and as many tick marks are kept;
//!   later ones are counted in [`MotionTrace::dropped`].
//!
//! An animation is keyed by the address of its state ([`MotionStep::key`]):
//! a widget kept across frames keeps its key, so a key that changes every
//! frame reveals state recreated (or copied) on each rebuild.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Maximum steps (and tick marks) kept by one trace.
pub const CAPACITY: usize = 400_000;

static ENABLED: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<MotionTrace> = Mutex::new(MotionTrace::new());

iron_thread_store::thread_store! {
    static OWNER: Cell<&'static str> = const { Cell::new("") };
}

/// What kind of motion produced a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    /// [`SpringSolver::step`](crate::motion::SpringSolver::step); `a` stiffness, `b` damping ratio.
    Spring,
    /// A duration and easing curve tween; `a` duration in seconds, `b` normalized time.
    Tween,
    /// [`RippleState::update`](crate::motion::RippleState::update); value is radius
    /// over the maximum radius, `a` opacity, `b` phase (0 idle .. 3 fading).
    Ripple,
}
impl StepKind {
    /// Short lowercase name used in exports.
    pub fn name(self) -> &'static str {
        match self {
            Self::Spring => "spring",
            Self::Tween => "tween",
            Self::Ripple => "ripple",
        }
    }
}

/// One step of one animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionStep {
    /// Host tick index ([`TickMark::tick`]) the step ran in; 0 before the first mark.
    pub tick: u64,
    /// Address of the animation state: stable while the state lives in place.
    pub key: usize,
    /// Kind of motion.
    pub kind: StepKind,
    /// Type name of the widget being ticked when the step ran ("" outside a tick).
    pub owner: &'static str,
    /// Seconds the step advanced.
    pub dt: f32,
    /// Value before the step.
    pub from: f32,
    /// Value after the step.
    pub value: f32,
    /// Target the animation moves to.
    pub target: f32,
    /// Velocity after the step, in units per second (0 when not tracked).
    pub velocity: f32,
    /// Whether the animation is still running after the step.
    pub active: bool,
    /// Kind-specific parameter (see [`StepKind`]).
    pub a: f32,
    /// Kind-specific parameter (see [`StepKind`]).
    pub b: f32,
}

/// One host animation tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TickMark {
    /// Index, from 1.
    pub tick: u64,
    /// Host time of the tick, in milliseconds from an arbitrary origin.
    pub t_ms: f64,
    /// Seconds the host handed to the widget tree.
    pub dt: f32,
    /// Whether the host applied reduced motion in this tick.
    pub reduced_motion: bool,
}

/// Everything recorded since the trace was enabled (or last taken).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MotionTrace {
    /// Host ticks, in order.
    pub ticks: Vec<TickMark>,
    /// Host time of each presented frame, in milliseconds.
    pub presents_ms: Vec<f64>,
    /// Animation steps, in order.
    pub steps: Vec<MotionStep>,
    /// Records refused because the trace was full.
    pub dropped: u64,
}
impl MotionTrace {
    const fn new() -> Self {
        Self {
            ticks: Vec::new(),
            presents_ms: Vec::new(),
            steps: Vec::new(),
            dropped: 0,
        }
    }
}

/// Whether the trace records. One relaxed load: the only cost while off.
#[inline]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Turns the trace on or off. Turning it on keeps what was recorded before.
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// Takes (and clears) everything recorded so far.
pub fn take() -> MotionTrace {
    match STATE.lock() {
        Ok(mut s) => std::mem::take(&mut *s),
        Err(_) => MotionTrace::default(),
    }
}

fn with_state(f: impl FnOnce(&mut MotionTrace)) {
    if let Ok(mut s) = STATE.lock() {
        f(&mut s);
    }
}

/// Host: a tick of the widget tree starts at `t_ms`, advancing `dt` seconds.
pub fn begin_tick(t_ms: f64, dt: f32, reduced_motion: bool) {
    if !enabled() {
        return;
    }
    with_state(|s| {
        if s.ticks.len() >= CAPACITY {
            s.dropped += 1;
            return;
        }
        let tick = s.ticks.last().map_or(1, |t| t.tick + 1);
        s.ticks.push(TickMark {
            tick,
            t_ms,
            dt,
            reduced_motion,
        });
    });
}

/// Host: a frame was presented at `t_ms`.
pub fn mark_present(t_ms: f64) {
    if !enabled() {
        return;
    }
    with_state(|s| {
        if s.presents_ms.len() >= CAPACITY {
            s.dropped += 1;
        } else {
            s.presents_ms.push(t_ms);
        }
    });
}

/// Widget tree: `owner` is being ticked; returns the previous owner, to be
/// handed back to [`restore_owner`]. Call only while [`enabled`].
pub fn enter_owner(owner: &'static str) -> &'static str {
    OWNER.with(|o| o.replace(owner))
}

/// Restores the owner returned by [`enter_owner`].
pub fn restore_owner(previous: &'static str) {
    OWNER.with(|o| o.set(previous));
}

/// Records one step. `key` identifies the animation state (its address).
/// Fields `tick` and `owner` are filled in here.
#[allow(clippy::too_many_arguments)]
pub fn record(
    key: usize,
    kind: StepKind,
    dt: f32,
    from: f32,
    value: f32,
    target: f32,
    velocity: f32,
    active: bool,
    a: f32,
    b: f32,
) {
    if !enabled() {
        return;
    }
    let owner = OWNER.with(Cell::get);
    with_state(|s| {
        if s.steps.len() >= CAPACITY {
            s.dropped += 1;
            return;
        }
        let tick = s.ticks.last().map_or(0, |t| t.tick);
        s.steps.push(MotionStep {
            tick,
            key,
            kind,
            owner,
            dt,
            from,
            value,
            target,
            velocity,
            active,
            a,
            b,
        });
    });
}

/// Address of `state`, as a [`MotionStep::key`].
#[inline]
pub fn key_of<T>(state: &T) -> usize {
    std::ptr::from_ref(state) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::{SpringPreset, SpringSolver};

    /// Global state: one test covers off, on and take.
    #[test]
    fn records_only_while_enabled() {
        let mut s = SpringSolver::new(0.0, SpringPreset::DefaultSpatial);
        s.set_target(1.0);
        s.step(1.0 / 60.0);
        assert!(take().steps.is_empty());
        set_enabled(true);
        begin_tick(0.0, 1.0 / 60.0, false);
        let prev = enter_owner("Owner");
        s.step(1.0 / 60.0);
        restore_owner(prev);
        set_enabled(false);
        s.step(1.0 / 60.0);
        let t = take();
        let key = key_of(&s);
        let mine: Vec<MotionStep> = t.steps.into_iter().filter(|x| x.key == key).collect();
        assert_eq!(t.ticks.len(), 1);
        assert_eq!(mine.len(), 1);
        let Some(&step) = mine.first() else {
            return;
        };
        assert_eq!(step.owner, "Owner");
        assert_eq!(step.tick, 1);
        assert_eq!(step.kind, StepKind::Spring);
        assert!(step.value > step.from && step.value < 1.0);
        assert!(take().steps.iter().all(|x| x.key != key));
    }
}
