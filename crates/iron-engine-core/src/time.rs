//! Portable monotonic clock.
//!
//! `std::time::Instant::now()` panics at run time on `wasm32-unknown-unknown`,
//! so no `iron-engine-core` code may call it (`clippy.toml` forbids the type outside
//! this module). [`Instant`] reads a [`ClockSource`] instead:
//!
//! * on native targets the default source is `std::time::Instant` anchored at
//!   the first read, so behaviour is exactly the std monotonic clock;
//! * on `wasm32` time reads zero (nothing panics, time just does not advance)
//!   until the host calls [`set_clock_source`] once with, for example,
//!   `performance.now()`.
//!
//! The source can be set once per process; later calls are rejected and return
//! the offered source. On native targets the first read also fixes the
//! default source. On `wasm32` it does not: the zero read before the
//! host installs its clock is a placeholder, not a clock, so an app built
//! before the host's `init()` does not freeze time for the rest of the page.
//! Time still only moves forward: from zero to the installed clock's reading.
#![allow(clippy::disallowed_types)]

use std::ops::{Add, AddAssign, Sub, SubAssign};
use std::sync::{Arc, OnceLock};
pub use std::time::Duration;

/// Monotonic time provider injected by the host.
pub trait ClockSource: Send + Sync {
    /// Time elapsed since an arbitrary, fixed origin. Must never go backwards.
    fn now(&self) -> Duration;
}

/// Native default: `std::time::Instant` measured from the first read.
#[cfg(not(target_arch = "wasm32"))]
struct StdClock(std::time::Instant);
#[cfg(not(target_arch = "wasm32"))]
impl ClockSource for StdClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

static SOURCE: OnceLock<Arc<dyn ClockSource>> = OnceLock::new();

/// The installed source's reading. Native: the std default is fixed at the
/// first read. `wasm32`: zero until a clock is installed, which stays
/// possible after reads (see the module docs).
fn source_now() -> Duration {
    #[cfg(not(target_arch = "wasm32"))]
    {
        SOURCE
            .get_or_init(|| Arc::new(StdClock(std::time::Instant::now())))
            .now()
    }
    #[cfg(target_arch = "wasm32")]
    {
        SOURCE.get().map_or(Duration::ZERO, |clock| clock.now())
    }
}

/// Installs the process-wide clock. Native: succeeds only before the first
/// [`Instant::now`]. `wasm32`: succeeds until a clock is installed, reads
/// before that notwithstanding. Otherwise the rejected source is returned.
pub fn set_clock_source(clock: Arc<dyn ClockSource>) -> Result<(), Arc<dyn ClockSource>> {
    SOURCE.set(clock.clone())?;
    // The conductor budgets drains with the same clock (it has no dependency
    // on this crate, so it is told once, here).
    let _ = iron_engine_runtime::conductor::set_clock(Arc::new(move || clock.now()));
    Ok(())
}

/// Monotonic point in time, comparable and subtractable like `std::time::Instant`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant(Duration);

impl Instant {
    /// Current reading of the installed [`ClockSource`]. While a test controls
    /// the clock ([`iron_engine_runtime::conductor::freeze_time`], [`iron_engine_runtime::conductor::advance_time`])
    /// it follows the conductor's controlled clock, from where it was then.
    pub fn now() -> Self {
        let raw = source_now();
        if !iron_engine_runtime::conductor::time_controlled() {
            return Self(raw);
        }
        controlled(raw)
    }

    /// Time since this instant (zero if the clock somehow reads earlier).
    pub fn elapsed(&self) -> Duration {
        Self::now().saturating_duration_since(*self)
    }

    /// `self - earlier`, or zero when `earlier` is later.
    pub fn saturating_duration_since(&self, earlier: Self) -> Duration {
        self.0.saturating_sub(earlier.0)
    }

    /// Same as [`Instant::saturating_duration_since`] (std semantics since 1.60).
    pub fn duration_since(&self, earlier: Self) -> Duration {
        self.saturating_duration_since(earlier)
    }

    /// Returns the time elapsed since `earlier`, or None when `earlier` is later.
    pub fn checked_duration_since(&self, earlier: Self) -> Option<Duration> {
        self.0.checked_sub(earlier.0)
    }

    /// Returns this instant plus `duration`, or None on overflow.
    pub fn checked_add(&self, duration: Duration) -> Option<Self> {
        self.0.checked_add(duration).map(Self)
    }

    /// Returns this instant minus `duration`, or None on underflow.
    pub fn checked_sub(&self, duration: Duration) -> Option<Self> {
        self.0.checked_sub(duration).map(Self)
    }
}

impl Add<Duration> for Instant {
    type Output = Instant;
    fn add(self, rhs: Duration) -> Instant {
        self.checked_add(rhs).unwrap_or(Instant(Duration::MAX))
    }
}
impl AddAssign<Duration> for Instant {
    fn add_assign(&mut self, rhs: Duration) {
        *self = *self + rhs;
    }
}
impl Sub<Duration> for Instant {
    type Output = Instant;
    fn sub(self, rhs: Duration) -> Instant {
        Instant(self.0.saturating_sub(rhs))
    }
}
impl SubAssign<Duration> for Instant {
    fn sub_assign(&mut self, rhs: Duration) {
        *self = *self - rhs;
    }
}
impl Sub<Instant> for Instant {
    type Output = Duration;
    fn sub(self, rhs: Instant) -> Duration {
        self.saturating_duration_since(rhs)
    }
}

/// Wall-clock time since the Unix epoch, as installed by the host.
pub type WallClockFn = fn() -> Duration;

static WALL_CLOCK: OnceLock<WallClockFn> = OnceLock::new();

/// Installs the wall-clock reader (`Date.now()` in the browser). Only the first
/// call wins; the rejected function is returned. Native targets need none.
pub fn set_wall_clock(clock: WallClockFn) -> Result<(), WallClockFn> {
    WALL_CLOCK.set(clock)
}

/// Time since 1970-01-01 UTC. Native: the system clock. `wasm32`: the clock
/// installed with [`set_wall_clock`], or zero before that (`SystemTime::now()`
/// panics on `wasm32-unknown-unknown`). Not monotonic; use [`Instant`] to
/// measure intervals.
pub fn unix_time() -> Duration {
    if let Some(clock) = WALL_CLOCK.get() {
        return clock();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
    }
    #[cfg(target_arch = "wasm32")]
    {
        Duration::ZERO
    }
}

/// Distance (ns, signed) from the conductor's clock to this one, taken when
/// the control began, and the last reading given (time never goes back).
static CONTROL_OFFSET: OnceLock<i128> = OnceLock::new();
static LAST_CONTROLLED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn controlled(raw: Duration) -> Instant {
    let conductor = iron_engine_runtime::conductor::clock_now().as_nanos() as i128;
    let offset = *CONTROL_OFFSET.get_or_init(|| raw.as_nanos() as i128 - conductor);
    let nanos = u64::try_from((conductor + offset).max(0)).unwrap_or(u64::MAX);
    let last = LAST_CONTROLLED.fetch_max(nanos, std::sync::atomic::Ordering::Relaxed);
    Instant(Duration::from_nanos(nanos.max(last)))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instants_are_monotonic_and_arithmetic_saturates() {
        let a = Instant::now();
        let b = Instant::now();
        assert!(b >= a);
        let later = a + Duration::from_millis(5);
        assert_eq!(later - a, Duration::from_millis(5));
        assert_eq!(a - later, Duration::ZERO);
        assert_eq!(a.checked_duration_since(later), None);
        assert_eq!(later - Duration::from_millis(5), a);
        assert_eq!(a.checked_sub(Duration::MAX), None);
        assert!(a.elapsed() < Duration::from_secs(60));
    }
}
