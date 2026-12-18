//! Monotonic time for the conductor: drain budgets, timers, deadlines and
//! the timed waits of [`Mailbox`](crate::conductor::Mailbox) and [`Reply`](crate::conductor::Reply).
//!
//! `std::time::Instant::now()` panics on `wasm32-unknown-unknown`, so this
//! is the only module that reads it, and only as the native default:
//!
//! * the host injects a process-wide reading with [`set_clock`]
//!   (`iron_engine_core::time` forwards its clock source here; a browser host never
//!   calls this crate's function directly). Without one, native targets read
//!   the std monotonic clock and wasm32 reads zero.
//! * a test enters a [`VirtualClock`] on its own thread
//!   ([`VirtualClock::enter`], or a [`TestRuntime`](crate::conductor::TestRuntime)):
//!   from then on [`now`] on that thread reads the virtual time, which only
//!   moves when the test calls [`VirtualClock::advance`]. Other threads and
//!   other tests are not affected (thread-local, restored on drop).
//!
//! Everything that schedules (a [`MainConductor`](crate::conductor::MainConductor), a
//! [`Conductor`](crate::conductor::Conductor), a [`Sleep`](crate::conductor::timer::Sleep)) captures
//! the thread's [`Clock`] when it is created, so a conductor built under a
//! virtual clock keeps using it from any thread.
use crate::conductor::queue::DeadlineQueue;
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::task::Waker;
use std::time::Duration;

/// Monotonic reading since an arbitrary fixed origin.
pub type ClockFn = Arc<dyn Fn() -> Duration + Send + Sync>;

static CLOCK: OnceLock<ClockFn> = OnceLock::new();

iron_thread_store::thread_store! {
    static CURRENT: RefCell<Option<VirtualClock>> = const { RefCell::new(None) };
}

/// Installs the process-wide clock. Only the first call wins; the rejected
/// clock is returned.
pub fn set_clock(clock: ClockFn) -> Result<(), ClockFn> {
    CLOCK.set(clock)
}

/// Current reading of this thread's clock: the entered [`VirtualClock`] if
/// any, else the installed clock (or the native default). Monotonic, never
/// panics (also on wasm32, where it reads zero without an installed clock).
pub fn now() -> Duration {
    if let Some(time) = CURRENT.with(|c| c.borrow().as_ref().map(VirtualClock::now)) {
        return time;
    }
    system_now()
}

/// The process clock, whatever clock the calling thread entered.
pub(crate) fn system_now() -> Duration {
    controlled_time(raw_system_now())
}

/// The time source a conductor, a timer or a deadline counts with.
#[derive(Debug, Clone, Default)]
pub enum Clock {
    /// The process-wide clock: the one installed with [`set_clock`], else the
    /// std monotonic clock (native) or zero (wasm32).
    #[default]
    System,
    /// Virtual time that only moves when a test advances it.
    Virtual(VirtualClock),
}

impl Clock {
    /// This thread's clock: the entered [`VirtualClock`], else [`Clock::System`].
    pub fn current() -> Self {
        CURRENT
            .with(|c| c.borrow().clone())
            .map_or(Self::System, Self::Virtual)
    }
    /// Current reading.
    pub fn now(&self) -> Duration {
        match self {
            Self::System => system_now(),
            Self::Virtual(clock) => clock.now(),
        }
    }
    /// `now + timeout`, or `None` (no limit) when that is not representable,
    /// as with `Instant::checked_add`.
    pub fn deadline_after(&self, timeout: Duration) -> Option<Duration> {
        self.now().checked_add(timeout)
    }
}

#[derive(Debug, Default)]
struct VirtualState {
    now: Duration,
    sleepers: DeadlineQueue<Waker>,
}

#[derive(Debug, Default)]
struct VirtualInner {
    state: Mutex<VirtualState>,
    /// Signalled when a sleeper registers (see [`VirtualClock::wait_for_sleepers`]).
    registered: Condvar,
}

/// Deterministic clock for tests: starts at zero and moves only through
/// [`advance`](Self::advance). Clones share the same time.
///
/// Everything that waits on it registers a deadline here (a sleeping future,
/// a blocked `recv_timeout`, a conductor's worker); `advance` wakes exactly
/// the waiters whose deadline it reaches, so no test sleeps for real.
#[derive(Debug, Clone, Default)]
pub struct VirtualClock {
    inner: Arc<VirtualInner>,
}

/// Restores the thread's previous clock when dropped. Not `Send`: it belongs
/// to the thread that entered the clock.
#[derive(Debug)]
#[must_use = "the virtual clock is left as soon as the guard is dropped"]
pub struct ClockGuard {
    previous: Option<VirtualClock>,
    _not_send: PhantomData<Rc<()>>,
}

impl Drop for ClockGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        CURRENT.with(|c| *c.borrow_mut() = previous);
    }
}

impl VirtualClock {
    /// A clock at time zero with no sleepers.
    pub fn new() -> Self {
        Self::default()
    }
    /// Makes this the clock of the current thread until the guard drops:
    /// [`now`], [`Clock::current`] and everything created on this thread
    /// afterwards read it.
    pub fn enter(&self) -> ClockGuard {
        let previous = CURRENT.with(|c| c.borrow_mut().replace(self.clone()));
        ClockGuard {
            previous,
            _not_send: PhantomData,
        }
    }
    /// Current virtual time.
    pub fn now(&self) -> Duration {
        crate::conductor::lock(&self.inner.state).now
    }
    /// Moves time forward by `step` and wakes every waiter whose deadline is
    /// reached. Wakers run after the clock's lock is released.
    pub fn advance(&self, step: Duration) {
        let woken = {
            let mut state = crate::conductor::lock(&self.inner.state);
            state.now = state.now.saturating_add(step);
            let now = state.now;
            let mut woken = Vec::new();
            while let Some((_, _, waker)) = state.sleepers.pop_due(now) {
                woken.push(waker);
            }
            woken
        };
        for waker in woken {
            waker.wake();
        }
    }
    /// Moves time forward to `time` (no-op if it is already later).
    pub fn advance_to(&self, time: Duration) {
        let step = time.saturating_sub(self.now());
        self.advance(step);
    }
    /// Earliest deadline somebody waits for.
    pub fn next_deadline(&self) -> Option<Duration> {
        crate::conductor::lock(&self.inner.state)
            .sleepers
            .next_deadline()
    }
    /// Number of registered waiters.
    pub fn sleepers(&self) -> usize {
        crate::conductor::lock(&self.inner.state).sleepers.len()
    }
    /// Blocks (in real time, at most `real_timeout`) until at least `count`
    /// waiters are registered. Lets a test advance time only after a worker
    /// thread is really waiting, without polling. Returns whether they are.
    pub fn wait_for_sleepers(&self, count: usize, real_timeout: Duration) -> bool {
        let state = crate::conductor::lock(&self.inner.state);
        let (state, _) = self
            .inner
            .registered
            .wait_timeout_while(state, real_timeout, |s| s.sleepers.len() < count)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.sleepers.len() >= count
    }
    /// Blocks (in real time, at most `real_timeout`) until somebody waits
    /// for a deadline at or before `at`. Unlike counting sleepers, this
    /// ignores a worker's stale wait for a later deadline that it is about to
    /// replace. Returns whether such a waiter is registered.
    pub fn wait_for_deadline(&self, at: Duration, real_timeout: Duration) -> bool {
        let state = crate::conductor::lock(&self.inner.state);
        let (state, _) = self
            .inner
            .registered
            .wait_timeout_while(state, real_timeout, |s| {
                s.sleepers.next_deadline().is_none_or(|next| next > at)
            })
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state
            .sleepers
            .next_deadline()
            .is_some_and(|next| next <= at)
    }
    /// Registers (or moves, with `key`) a waiter woken once time reaches
    /// `at`. `None` when `at` already passed: the caller must not wait.
    pub(crate) fn register(&self, key: Option<u64>, at: Duration, waker: Waker) -> Option<u64> {
        let mut state = crate::conductor::lock(&self.inner.state);
        if state.now >= at {
            if let Some(key) = key {
                state.sleepers.remove(key);
            }
            return None;
        }
        let key = match key {
            Some(key) => {
                state.sleepers.insert_with_id(key, at, waker);
                key
            }
            None => state.sleepers.insert(at, waker),
        };
        drop(state);
        self.inner.registered.notify_all();
        Some(key)
    }
    pub(crate) fn unregister(&self, key: u64) {
        let removed = crate::conductor::lock(&self.inner.state)
            .sleepers
            .remove(key);
        drop(removed);
    }
}

/// Waits on `cond` until it is notified or `deadline` (in `clock`'s time)
/// passes; `None` waits without limit. Returns the guard and `true` when the
/// deadline had already passed (the caller re-checks its condition either
/// way). Under a virtual clock the wait has no real timeout: `waker` (which
/// must lock the same mutex, then notify `cond`) is registered with the
/// clock, so advancing time wakes it without a lost wake-up.
pub(crate) fn wait_until<'a, T>(
    clock: &Clock,
    cond: &Condvar,
    guard: MutexGuard<'a, T>,
    deadline: Option<Duration>,
    waker: &dyn Fn() -> Waker,
) -> (MutexGuard<'a, T>, bool) {
    let Some(deadline) = deadline else {
        let guard = cond
            .wait(guard)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        return (guard, false);
    };
    match clock {
        Clock::System => {
            let now = system_now();
            if now >= deadline {
                return (guard, true);
            }
            let guard = cond
                .wait_timeout(guard, deadline - now)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
            (guard, false)
        }
        Clock::Virtual(virtual_clock) => {
            let Some(key) = virtual_clock.register(None, deadline, waker()) else {
                return (guard, true);
            };
            let guard = cond
                .wait(guard)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            virtual_clock.unregister(key);
            (guard, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::Wake;

    struct Count(AtomicUsize);
    impl Wake for Count {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn virtual_time_is_thread_local_and_restored() {
        let before = now();
        let clock = VirtualClock::new();
        {
            let _guard = clock.enter();
            assert_eq!(now(), Duration::ZERO);
            clock.advance(Duration::from_secs(3));
            assert_eq!(now(), Duration::from_secs(3));
            assert!(matches!(Clock::current(), Clock::Virtual(_)));
            let other = std::thread::spawn(|| matches!(Clock::current(), Clock::System));
            assert_eq!(other.join().ok(), Some(true), "other threads keep theirs");
        }
        assert!(matches!(Clock::current(), Clock::System));
        assert!(now() >= before);
    }

    #[test]
    fn advance_wakes_only_the_due_waiters() {
        let clock = VirtualClock::new();
        let count = Arc::new(Count(AtomicUsize::new(0)));
        let early = clock.register(None, Duration::from_millis(10), Waker::from(count.clone()));
        let late = clock.register(None, Duration::from_millis(30), Waker::from(count.clone()));
        assert!(early.is_some() && late.is_some());
        assert_eq!(clock.next_deadline(), Some(Duration::from_millis(10)));
        clock.advance(Duration::from_millis(9));
        assert_eq!(count.0.load(Ordering::SeqCst), 0);
        clock.advance(Duration::from_millis(1));
        assert_eq!(count.0.load(Ordering::SeqCst), 1);
        assert_eq!(clock.sleepers(), 1);
        assert_eq!(
            clock.register(None, Duration::from_millis(10), Waker::from(count.clone())),
            None,
            "a deadline already reached does not wait"
        );
        clock.advance_to(Duration::from_millis(30));
        assert_eq!(count.0.load(Ordering::SeqCst), 2);
        assert_eq!(clock.next_deadline(), None);
        assert_eq!(Clock::Virtual(clock).deadline_after(Duration::MAX), None);
    }
}

/// Process-wide control of the system clock, for automated tests that drive
/// a running app (an MCP client): time can be frozen, moved forward by hand
/// and resumed. It acts on the system clock only (an entered
/// [`VirtualClock`] is untouched) and costs one relaxed load while unused.
#[derive(Clone, Copy)]
struct TimeControl {
    /// Real time spent frozen and resumed (subtracted).
    lag: Duration,
    /// Time added by hand (added).
    ahead: Duration,
    /// Raw system reading when the clock was frozen.
    frozen_at: Option<Duration>,
}

static CONTROLLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static CONTROL: Mutex<TimeControl> = Mutex::new(TimeControl {
    lag: Duration::ZERO,
    ahead: Duration::ZERO,
    frozen_at: None,
});

fn control() -> MutexGuard<'static, TimeControl> {
    CONTROL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A raw system reading as the controlled time: unchanged until
/// [`freeze_time`] or [`advance_time`] is first used. While frozen it is
/// exactly the time of the freeze plus what was advanced since.
fn controlled_time(raw: Duration) -> Duration {
    if !CONTROLLED.load(std::sync::atomic::Ordering::Relaxed) {
        return raw;
    }
    let c = *control();
    c.frozen_at.unwrap_or(raw).saturating_sub(c.lag) + c.ahead
}

/// Whether the system clock is controlled (it was frozen or advanced by
/// hand at least once): other clocks then follow [`now`].
pub fn time_controlled() -> bool {
    CONTROLLED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Stops the system clock where it is (time reads stay put).
pub fn freeze_time() {
    let mut c = control();
    if c.frozen_at.is_none() {
        c.frozen_at = Some(raw_system_now());
    }
    CONTROLLED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Moves the system clock forward by `by` (frozen or not).
pub fn advance_time(by: Duration) {
    control().ahead += by;
    CONTROLLED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Lets a frozen clock run again from where it stopped (no jump).
pub fn resume_time() {
    let mut c = control();
    if let Some(at) = c.frozen_at.take() {
        c.lag += raw_system_now().saturating_sub(at);
    }
}

/// Whether the system clock is frozen.
pub fn time_frozen() -> bool {
    CONTROLLED.load(std::sync::atomic::Ordering::Relaxed) && control().frozen_at.is_some()
}

/// Real monotonic time for bounded waits (the park loop of `block_on`): never
/// frozen, never replaced by [`set_clock`], so a wait of a real duration
/// always ends. Origin: first call. Not on wasm32, where `block_on` does not
/// wait in a loop (there are no other threads to wake it).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn wall_now() -> Duration {
    #[allow(clippy::disallowed_types)]
    static WALL: OnceLock<std::time::Instant> = OnceLock::new();
    #[allow(clippy::disallowed_types)]
    WALL.get_or_init(std::time::Instant::now).elapsed()
}

fn raw_system_now() -> Duration {
    if let Some(clock) = CLOCK.get() {
        return clock();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        #[allow(clippy::disallowed_types)]
        static ORIGIN: OnceLock<std::time::Instant> = OnceLock::new();
        #[allow(clippy::disallowed_types)]
        ORIGIN.get_or_init(std::time::Instant::now).elapsed()
    }
    #[cfg(target_arch = "wasm32")]
    {
        Duration::ZERO
    }
}
