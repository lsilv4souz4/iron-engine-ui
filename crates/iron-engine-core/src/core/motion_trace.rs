//! Trace of animation motion: each step of a [`SpringTrack`]
//! (value, target, velocity and the `dt` received), to check whether the motion
//! advances in regular steps from frame to frame.
//!
//! Off by default and with no cost beyond a `Cell<bool>` read per step. The
//! host turns it on with [`set_enabled`] (`iron-host-winit` does so when the
//! `IRON_MOTION_CSV` variable exists) and collects each frame's samples with [`take`].
//!
//! [`SpringTrack`]: crate::core::animation::SpringTrack

use std::cell::{Cell, RefCell};

/// One step of a spring.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionSample {
    /// Identifies the spring within the frame (track address; changes if the
    /// widget is recreated).
    pub track: usize,
    /// Time received by the step, in seconds.
    pub dt: f32,
    /// Value after the step.
    pub value: f32,
    /// Target of the spring.
    pub target: f32,
    /// Velocity after the step (units per second).
    pub velocity: f32,
    /// Whether the spring settled in this step.
    pub settled: bool,
}

iron_thread_store::thread_store! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static SAMPLES: RefCell<Vec<MotionSample>> = const { RefCell::new(Vec::new()) };
}

/// Turns the trace on or off on this thread (the interface thread).
pub fn set_enabled(enabled: bool) {
    ENABLED.with(|e| e.set(enabled));
    if !enabled {
        SAMPLES.with(|s| s.borrow_mut().clear());
    }
}

/// Whether the trace is on for this thread.
pub fn is_enabled() -> bool {
    ENABLED.with(Cell::get)
}

/// Records a step (only when on).
pub(crate) fn record(sample: impl FnOnce() -> MotionSample) {
    if is_enabled() {
        let sample = sample();
        SAMPLES.with(|s| s.borrow_mut().push(sample));
    }
}

/// Returns and empties the steps recorded since the last call.
pub fn take() -> Vec<MotionSample> {
    SAMPLES.with(|s| std::mem::take(&mut *s.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::animation::SpringTrack;
    use md3_design::motion::SpringPreset;

    #[test]
    fn records_each_spring_step_only_when_enabled() {
        let mut track = SpringTrack::new(0.0, SpringPreset::DefaultEffects);
        track.set_target(1.0);
        track.tick(1.0 / 60.0);
        assert!(take().is_empty(), "disabled does not record");

        set_enabled(true);
        for _ in 0..3 {
            track.tick(1.0 / 60.0);
        }
        let samples = take();
        set_enabled(false);
        assert_eq!(samples.len(), 3);
        assert!(samples.windows(2).all(|w| w[1].value > w[0].value));
        assert!(samples.iter().all(|s| s.target == 1.0 && !s.settled));
        assert!(take().is_empty(), "take esvazia");
    }
}
