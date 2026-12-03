//! Clocks for deadlines: monotonic in the app, manual in tests.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

/// Monotonic time since an arbitrary origin.
pub trait SecurityClock: std::fmt::Debug {
    /// Current time since the clock's origin.
    fn now(&self) -> Duration;
}

/// Portable monotonic clock (`iron_engine_core::time::Instant`, also on wasm32).
#[derive(Debug, Clone, Copy, Default)]
pub struct MonotonicClock;

fn origin() -> iron_engine_core::time::Instant {
    static ORIGIN: OnceLock<iron_engine_core::time::Instant> = OnceLock::new();
    *ORIGIN.get_or_init(iron_engine_core::time::Instant::now)
}

impl SecurityClock for MonotonicClock {
    fn now(&self) -> Duration {
        iron_engine_core::time::Instant::now().duration_since(origin())
    }
}

/// Clock moved by hand (tests, demos). Clones share the time.
#[derive(Debug, Clone, Default)]
pub struct ManualClock(Rc<Cell<Duration>>);

impl ManualClock {
    /// Clock at zero.
    pub fn new() -> Self {
        Self::default()
    }
    /// Moves the time forward by `by`.
    pub fn advance(&self, by: Duration) {
        self.0.set(self.0.get().saturating_add(by));
    }
    /// Sets the time to `at`.
    pub fn set(&self, at: Duration) {
        self.0.set(at);
    }
}

impl SecurityClock for ManualClock {
    fn now(&self) -> Duration {
        self.0.get()
    }
}
