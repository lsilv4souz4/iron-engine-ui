//! Motion trace hooks for hosts: the per-step record of every animation lives
//! in [`md3_design::motion::trace`] (re-exported here as [`trace`]); this module stamps
//! host ticks and presented frames with one shared clock.
//!
//! Off by default: each hook is one relaxed atomic load until an application
//! calls [`trace::set_enabled`]. Nothing runs while the screen is still,
//! since hosts call these hooks only from a tick or a present.
pub use md3_design::motion::trace;

use crate::time::Instant;
use std::sync::OnceLock;

static EPOCH: OnceLock<Instant> = OnceLock::new();

/// Milliseconds since the first call (the trace's time origin).
pub fn now_ms() -> f64 {
    let epoch = *EPOCH.get_or_init(Instant::now);
    Instant::now()
        .saturating_duration_since(epoch)
        .as_secs_f64()
        * 1000.0
}

/// Host: a tick of the main widget tree starts now, advancing `dt` seconds.
#[inline]
pub fn begin_tick(dt: f32, reduced_motion: bool) {
    if trace::enabled() {
        trace::begin_tick(now_ms(), dt, reduced_motion);
    }
}

/// Host: the main window presented a frame now.
#[inline]
pub fn mark_present() {
    if trace::enabled() {
        trace::mark_present(now_ms());
    }
}
