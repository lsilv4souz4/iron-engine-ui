//! Timers, deadlines, sleeping futures and retry with backoff.
//!
//! There is no timer thread and nothing polls. Who waits for time depends on
//! where the work lives:
//!
//! * **UI thread.** [`MainHandle::run_after`](crate::conductor::MainHandle::run_after)
//!   and [`MainHandle::interval`](crate::conductor::MainHandle::interval) put the job in
//!   the [`MainConductor`](crate::conductor::MainConductor)'s deadline queue. The host
//!   asks [`MainConductor::time_until_next_timer`](crate::conductor::MainConductor::time_until_next_timer)
//!   before it sleeps (winit `ControlFlow::WaitUntil` natively, one
//!   `setTimeout` on the web) and stays in plain `Wait` while no timer
//!   exists. Due timers run as jobs of the normal drain, inside its
//!   [`DrainBudget`](crate::conductor::DrainBudget).
//! * **Actor.** [`ConductorHandle::run_after`](crate::conductor::ConductorHandle::run_after)
//!   and [`ConductorHandle::interval`](crate::conductor::ConductorHandle::interval) live
//!   in the conductor's own queue; its worker waits for "next message or
//!   next deadline" in one timed receive of its mailbox.
//! * **Futures.** [`sleep`] completes at a deadline. It is driven by the
//!   thread's [`VirtualClock`](crate::conductor::VirtualClock) when one is entered, by
//!   [`block_on`](crate::conductor::block_on) when polled inside it, or by the
//!   `MainConductor` created on this thread (the UI thread, also for
//!   [`spawn_local`](crate::conductor::spawn_local) on the web).
//!
//! **Missed ticks** of an interval are coalesced, never replayed in a burst:
//! if the host was busy for three periods, the job runs once and the next
//! tick stays on the original phase (`start + k * period`, the first one
//! after now). Periods shorter than [`MIN_PERIOD`] are raised to it.
use crate::conductor::cancel::{CancellationToken, TaskHandle};
use crate::conductor::clock::Clock;
use crate::conductor::queue::DeadlineQueue;
use crate::conductor::timer_stats::FireScope;
pub use crate::conductor::timer_stats::{
    current_fire, LatenessHistogram, TimerFire, TimerKind, TimerObserver, TimerSlot, TimerStats,
    LATENESS_BUCKETS_US, TIMER_STATS_SLOTS,
};
use crate::conductor::MailboxError;
use std::cell::RefCell;
use std::future::{poll_fn, Future};
use std::pin::{pin, Pin};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

/// Shortest interval period; shorter ones are raised to it so an interval
/// can never keep a drain busy.
pub const MIN_PERIOD: Duration = Duration::from_millis(1);

// ---------------------------------------------------------------------------
// Deadline

/// A point in time on a [`Clock`] (the thread's clock when created), or
/// never. Use it to drop work that starts too late
/// ([`MainHandle::post_before`](crate::conductor::MainHandle::post_before),
/// [`ConductorHandle::tell_before`](crate::conductor::ConductorHandle::tell_before)) or
/// to bound a loop inside an actor.
#[derive(Debug, Clone)]
pub struct Deadline {
    clock: Clock,
    at: Option<Duration>,
}

impl Deadline {
    /// `timeout` from now on this thread's clock; a timeout too large to
    /// represent never expires.
    pub fn after(timeout: Duration) -> Self {
        let clock = Clock::current();
        let at = clock.deadline_after(timeout);
        Self { clock, at }
    }
    /// A deadline that never expires.
    pub fn never() -> Self {
        Self {
            clock: Clock::current(),
            at: None,
        }
    }
    /// The clock reading at which it expires (`None`: never).
    pub fn at(&self) -> Option<Duration> {
        self.at
    }
    /// True once the clock reached it.
    pub fn is_expired(&self) -> bool {
        self.at.is_some_and(|at| self.clock.now() >= at)
    }
    /// Time left (zero once expired; `None`: never expires).
    pub fn remaining(&self) -> Option<Duration> {
        self.at.map(|at| at.saturating_sub(self.clock.now()))
    }
    /// A future that completes when the deadline expires.
    pub fn sleep(&self) -> Sleep {
        Sleep {
            clock: self.clock.clone(),
            at: self.at,
            registration: Registration::None,
        }
    }
}

// ---------------------------------------------------------------------------
// Timer queues (UI conductor and actors)

pub(crate) enum TimerJob<C: ?Sized> {
    Once(Box<dyn FnOnce(&mut C) + Send>),
    Every(Box<dyn FnMut(&mut C) + Send>, Duration),
}

pub(crate) struct TimerEntry<C: ?Sized> {
    pub(crate) job: TimerJob<C>,
    pub(crate) token: CancellationToken,
    /// Reported in [`TimerFire::kind`].
    pub(crate) kind: TimerKind,
    /// Requested delay or period, reported in [`TimerFire::period`].
    pub(crate) requested: Duration,
}

/// Bounded deadline queue of jobs on a context `C`.
pub(crate) struct TimerQueue<C: ?Sized> {
    queue: DeadlineQueue<TimerEntry<C>>,
    capacity: usize,
    /// Bumped on every change of the queue; read without the lock (see
    /// [`TimerQueue::epoch`]).
    epoch: Arc<AtomicU64>,
}

impl<C: ?Sized> TimerQueue<C> {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            queue: DeadlineQueue::default(),
            capacity: capacity.max(1),
            epoch: Arc::new(AtomicU64::new(0)),
        }
    }
    /// Counter bumped by every change of the queue (schedule, removal,
    /// fire, re-arm). A reader compares it with a value taken earlier to
    /// know, without locking, whether the earliest deadline may have moved.
    pub(crate) fn epoch(&self) -> Arc<AtomicU64> {
        self.epoch.clone()
    }
    fn changed(&self) {
        self.epoch.fetch_add(1, Ordering::Release);
    }
    /// Adds a timer; `true` when it became the earliest one (the waiting
    /// side must then re-arm its sleep).
    pub(crate) fn schedule(
        &mut self,
        at: Duration,
        entry: TimerEntry<C>,
    ) -> Result<(u64, bool), MailboxError> {
        if self.queue.len() >= self.capacity {
            // Cancelled timers do not count against the capacity. Their jobs
            // are dropped here; a job's destructor must not touch timers.
            drop(self.queue.remove_where(|e| e.token.is_cancelled()));
            self.changed();
            if self.queue.len() >= self.capacity {
                drop(entry);
                return Err(MailboxError::Full);
            }
        }
        let earliest = self.queue.next_deadline().is_none_or(|first| at < first);
        self.changed();
        Ok((self.queue.insert(at, entry), earliest))
    }
    pub(crate) fn reinsert(&mut self, id: u64, at: Duration, entry: TimerEntry<C>) {
        self.changed();
        self.queue.insert_with_id(id, at, entry);
    }
    pub(crate) fn remove(&mut self, id: u64) -> Option<TimerEntry<C>> {
        let removed = self.queue.remove(id);
        if removed.is_some() {
            self.changed();
        }
        removed
    }
    /// Earliest live deadline; cancelled timers at the front are removed so
    /// they never wake the host, and returned so the caller drops them
    /// outside its lock. Allocates nothing when no timer is cancelled (the
    /// common case: `Vec::new` does not allocate until a push).
    pub(crate) fn next_deadline(&mut self) -> (Option<Duration>, Vec<TimerEntry<C>>) {
        let mut dead = Vec::new();
        while let Some((_, id, entry)) = self.queue.first() {
            if !entry.token.is_cancelled() {
                break;
            }
            if let Some(entry) = self.queue.remove(id) {
                dead.push(entry);
            }
        }
        if !dead.is_empty() {
            self.changed();
        }
        (self.queue.next_deadline(), dead)
    }
    pub(crate) fn pop_due(&mut self, now: Duration) -> Option<(u64, Duration, TimerEntry<C>)> {
        let popped = self.queue.pop_due(now);
        if popped.is_some() {
            self.changed();
        }
        popped
    }
    pub(crate) fn due_count(&self, now: Duration) -> usize {
        self.queue.due_count(now)
    }
    pub(crate) fn len(&self) -> usize {
        self.queue.len()
    }
    pub(crate) fn clear(&mut self) -> Vec<TimerEntry<C>> {
        self.changed();
        self.queue.drain_all()
    }
}

/// First tick of `period` after `now`, on the phase of `at` (missed ticks
/// are skipped, not replayed).
pub(crate) fn next_tick(at: Duration, period: Duration, now: Duration) -> Duration {
    let next = at.saturating_add(period);
    if next > now {
        return next;
    }
    let period_ns = period.as_nanos().max(1);
    let periods = (now - at).as_nanos() / period_ns + 1;
    let offset = period_ns.saturating_mul(periods);
    match u64::try_from(offset) {
        Ok(ns) => at.saturating_add(Duration::from_nanos(ns)),
        Err(_) => Duration::MAX,
    }
}

/// Interval ticks between `at` and `next` that were skipped.
fn skipped_ticks(at: Duration, next: Duration, period: Duration) -> u32 {
    let periods = next.saturating_sub(at).as_nanos() / period.as_nanos().max(1);
    u32::try_from(periods.saturating_sub(1)).unwrap_or(u32::MAX)
}

/// Runs one popped timer on `ctx`. A repeating timer is put back with its
/// next tick unless it was cancelled meanwhile (also from inside its job).
/// Returns the fire (see [`TimerFire`]), or `None` when it was skipped
/// because it was cancelled. While the job runs, [`current_fire`] returns
/// it.
pub(crate) fn run_timer<C: ?Sized>(
    queue: &Mutex<TimerQueue<C>>,
    clock: &Clock,
    (id, at, entry): (u64, Duration, TimerEntry<C>),
    ctx: &mut C,
) -> Option<TimerFire> {
    if entry.token.is_cancelled() {
        return None;
    }
    let fired = clock.now();
    let mut fire = TimerFire {
        kind: entry.kind,
        period: entry.requested,
        scheduled: at,
        fired,
        coalesced: 0,
    };
    match entry.job {
        TimerJob::Once(job) => {
            let _scope = FireScope::enter(fire);
            job(ctx);
        }
        TimerJob::Every(mut job, period) => {
            // Ticks already missed when the job starts.
            fire.coalesced = skipped_ticks(at, next_tick(at, period, fired), period);
            {
                let _scope = FireScope::enter(fire);
                job(ctx);
            }
            let next = next_tick(at, period, clock.now());
            // Every tick skipped up to the next one, including the ones
            // that passed while the job ran.
            fire.coalesced = skipped_ticks(at, next, period);
            let mut queue = crate::conductor::lock(queue);
            if !entry.token.is_cancelled() {
                queue.reinsert(
                    id,
                    next,
                    TimerEntry {
                        job: TimerJob::Every(job, period),
                        token: entry.token,
                        kind: entry.kind,
                        requested: entry.requested,
                    },
                );
            }
        }
    }
    Some(fire)
}

/// Token for a new timer: a child of `parent` when given.
pub(crate) fn timer_token(parent: Option<&CancellationToken>) -> CancellationToken {
    parent.map_or_else(CancellationToken::new, CancellationToken::child)
}

/// Handle that removes timer `id` from `queue` when dropped.
pub(crate) fn timer_handle<C: ?Sized + 'static>(
    queue: std::sync::Weak<Mutex<TimerQueue<C>>>,
    id: u64,
    token: CancellationToken,
) -> TaskHandle {
    TaskHandle::new(
        token,
        Some(Box::new(move || {
            if let Some(queue) = queue.upgrade() {
                let removed = crate::conductor::lock(&queue).remove(id);
                drop(removed);
            }
        })),
    )
}

// ---------------------------------------------------------------------------
// Sleep

/// Schedules a waker on the UI thread's `MainConductor`.
pub(crate) type MainSleepDriver = Rc<dyn Fn(Duration, Arc<Mutex<Waker>>) -> Option<TaskHandle>>;

iron_thread_store::thread_store! {
    static MAIN_DRIVER: RefCell<Option<(usize, MainSleepDriver)>> = const { RefCell::new(None) };
}

/// Makes `driver` (identified by `id`) the sleep driver of this thread.
pub(crate) fn install_main_driver(id: usize, driver: MainSleepDriver) {
    MAIN_DRIVER.with(|slot| *slot.borrow_mut() = Some((id, driver)));
}
/// Removes the driver `id` if it is still this thread's.
pub(crate) fn uninstall_main_driver(id: usize) {
    MAIN_DRIVER.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|(current, _)| *current == id) {
            *slot = None;
        }
    });
}
fn main_driver() -> Option<MainSleepDriver> {
    MAIN_DRIVER.with(|slot| slot.borrow().as_ref().map(|(_, d)| d.clone()))
}

enum Registration {
    None,
    Virtual(u64),
    Local(u64),
    Main {
        waker: Arc<Mutex<Waker>>,
        _timer: TaskHandle,
    },
}

/// Future that completes at a deadline; see [`sleep`].
#[must_use = "futures do nothing unless polled"]
pub struct Sleep {
    clock: Clock,
    at: Option<Duration>,
    registration: Registration,
}

impl std::fmt::Debug for Sleep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sleep").field("at", &self.at).finish()
    }
}

/// Completes `duration` from now, on this thread's clock.
///
/// Driven, in this order, by the entered [`VirtualClock`](crate::conductor::VirtualClock)
/// (tests), by [`block_on`](crate::conductor::block_on) when polled inside it, or by the
/// `MainConductor` created on this thread (its timer queue: the host sleeps
/// until it). Polled where none of them exists, it completes at once rather
/// than hang.
pub fn sleep(duration: Duration) -> Sleep {
    Deadline::after(duration).sleep()
}

/// Completes when `deadline` expires; see [`sleep`].
pub fn sleep_until(deadline: &Deadline) -> Sleep {
    deadline.sleep()
}

impl Sleep {
    fn release(&mut self) {
        match std::mem::replace(&mut self.registration, Registration::None) {
            Registration::Virtual(key) => {
                if let Clock::Virtual(clock) = &self.clock {
                    clock.unregister(key);
                }
            }
            Registration::Local(key) => crate::conductor::executor::unregister_local(key),
            Registration::Main { .. } | Registration::None => {}
        }
    }
}

impl Drop for Sleep {
    fn drop(&mut self) {
        self.release();
    }
}

impl Future for Sleep {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        // `None`: never expires, and nothing needs waking.
        let Some(at) = self.at else {
            return Poll::Pending;
        };
        if self.clock.now() >= at {
            self.release();
            return Poll::Ready(());
        }
        let this = &mut *self;
        if let Clock::Virtual(clock) = &this.clock {
            let key = match this.registration {
                Registration::Virtual(key) => Some(key),
                _ => None,
            };
            return match clock.register(key, at, cx.waker().clone()) {
                Some(key) => {
                    this.registration = Registration::Virtual(key);
                    Poll::Pending
                }
                None => {
                    this.registration = Registration::None;
                    Poll::Ready(())
                }
            };
        }
        match &this.registration {
            Registration::Main { waker, .. } => {
                crate::conductor::lock(waker).clone_from(cx.waker());
                return Poll::Pending;
            }
            Registration::Local(key) => {
                let key = *key;
                return match crate::conductor::executor::register_local(
                    Some(key),
                    at,
                    cx.waker().clone(),
                ) {
                    Some(_) => Poll::Pending,
                    None => {
                        this.registration = Registration::None;
                        Poll::Ready(())
                    }
                };
            }
            Registration::None | Registration::Virtual(_) => {}
        }
        if crate::conductor::executor::in_block_on() {
            return match crate::conductor::executor::register_local(None, at, cx.waker().clone()) {
                Some(key) => {
                    this.registration = Registration::Local(key);
                    Poll::Pending
                }
                None => Poll::Ready(()),
            };
        }
        if let Some(driver) = main_driver() {
            let waker = Arc::new(Mutex::new(cx.waker().clone()));
            if let Some(timer) = driver(at, waker.clone()) {
                this.registration = Registration::Main {
                    waker,
                    _timer: timer,
                };
                return Poll::Pending;
            }
        }
        // No driver on this thread: completing beats hanging forever.
        Poll::Ready(())
    }
}

// ---------------------------------------------------------------------------
// Timeout

/// The deadline of [`timeout`] passed first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Elapsed;

impl std::fmt::Display for Elapsed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("deadline elapsed")
    }
}
impl std::error::Error for Elapsed {}

/// Future returned by [`timeout`].
#[must_use = "futures do nothing unless polled"]
pub struct Timeout<F: Future> {
    future: Pin<Box<F>>,
    sleep: Sleep,
}

impl<F: Future> std::fmt::Debug for Timeout<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Timeout")
            .field("sleep", &self.sleep)
            .finish()
    }
}

/// Runs `future` with a time limit: `Err(Elapsed)` if `duration` passes
/// first ("cancel if it takes more than 5 s"). The future is dropped then.
pub fn timeout<F: Future>(duration: Duration, future: F) -> Timeout<F> {
    Timeout {
        future: Box::pin(future),
        sleep: sleep(duration),
    }
}

impl<F: Future> Future for Timeout<F> {
    type Output = Result<F::Output, Elapsed>;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if let Poll::Ready(output) = self.future.as_mut().poll(cx) {
            return Poll::Ready(Ok(output));
        }
        match Pin::new(&mut self.sleep).poll(cx) {
            Poll::Ready(()) => Poll::Ready(Err(Elapsed)),
            Poll::Pending => Poll::Pending,
        }
    }
}

// ---------------------------------------------------------------------------
// Retry with backoff

/// Deterministic jitter: the delay of attempt `n` is shortened by up to
/// `ratio` (0.0 to 1.0) of itself, by a fraction derived from `seed` and `n`
/// (SplitMix64). Two clients with different seeds spread out; the same seed
/// always gives the same delays, so tests stay exact. No RNG crate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Jitter {
    /// Seed of the sequence (for example a client or request id).
    pub seed: u64,
    /// Largest fraction removed from a delay, clamped to `0.0..=1.0`.
    pub ratio: f64,
}

/// How [`retry_with_backoff`] spaces its attempts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BackoffPolicy {
    /// Wait after the first failure.
    pub initial_delay: Duration,
    /// Multiplier per further failure (values below 1.0 count as 1.0).
    pub factor: f64,
    /// Cap of any single wait.
    pub max_delay: Duration,
    /// Attempts in total, the first one included (0 counts as 1).
    pub max_attempts: u32,
    /// Optional deterministic jitter.
    pub jitter: Option<Jitter>,
}

impl Default for BackoffPolicy {
    /// 100 ms, doubling, at most 10 s per wait, 5 attempts, no jitter.
    fn default() -> Self {
        Self {
            initial_delay: Duration::from_millis(100),
            factor: 2.0,
            max_delay: Duration::from_secs(10),
            max_attempts: 5,
            jitter: None,
        }
    }
}

pub(crate) fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

impl BackoffPolicy {
    /// Wait after failed attempt `attempt` (1-based):
    /// `min(max_delay, initial_delay * factor^(attempt - 1))`, then jitter.
    pub fn delay_after(&self, attempt: u32) -> Duration {
        let factor = if self.factor >= 1.0 { self.factor } else { 1.0 };
        let exponent = i32::try_from(attempt.saturating_sub(1)).unwrap_or(i32::MAX);
        let secs = self.initial_delay.as_secs_f64() * factor.powi(exponent);
        let delay = Duration::try_from_secs_f64(secs)
            .unwrap_or(self.max_delay)
            .min(self.max_delay);
        let Some(jitter) = self.jitter else {
            return delay;
        };
        let ratio = jitter.ratio.clamp(0.0, 1.0);
        let unit =
            (splitmix64(jitter.seed ^ u64::from(attempt)) >> 11) as f64 / (1u64 << 53) as f64;
        Duration::try_from_secs_f64(delay.as_secs_f64() * (1.0 - ratio * unit)).unwrap_or(delay)
    }
}

/// Why [`retry_with_backoff`] gave up.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RetryError<E> {
    /// Every attempt failed; `last` is the last error.
    Exhausted {
        /// Attempts made.
        attempts: u32,
        /// Error of the last attempt.
        last: E,
    },
    /// The token was cancelled (during an attempt or a wait).
    Cancelled {
        /// Attempts started.
        attempts: u32,
        /// Error of the last finished attempt, if any.
        last: Option<E>,
    },
}

impl<E: std::fmt::Display> std::fmt::Display for RetryError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Exhausted { attempts, last } => {
                write!(f, "gave up after {attempts} attempts: {last}")
            }
            Self::Cancelled { attempts, .. } => {
                write!(f, "cancelled after {attempts} attempts")
            }
        }
    }
}
impl<E: std::fmt::Debug + std::fmt::Display> std::error::Error for RetryError<E> {}

enum Either<A, B> {
    Left(A),
    Right(B),
}

/// Polls both; the first ready wins (the other is dropped).
async fn race<A: Future, B: Future>(a: A, b: B) -> Either<A::Output, B::Output> {
    let mut a = pin!(a);
    let mut b = pin!(b);
    poll_fn(|cx| {
        if let Poll::Ready(value) = a.as_mut().poll(cx) {
            return Poll::Ready(Either::Left(value));
        }
        if let Poll::Ready(value) = b.as_mut().poll(cx) {
            return Poll::Ready(Either::Right(value));
        }
        Poll::Pending
    })
    .await
}

/// Runs `operation(attempt)` (attempt counts from 1) until it succeeds, the
/// policy runs out of attempts, or `token` is cancelled; between failures it
/// waits [`BackoffPolicy::delay_after`] with [`sleep`]. Cancellation stops
/// the current attempt or wait at once (the attempt's future is dropped).
pub async fn retry_with_backoff<T, E, F, Fut>(
    policy: BackoffPolicy,
    token: CancellationToken,
    mut operation: F,
) -> Result<T, RetryError<E>>
where
    F: FnMut(u32) -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let max_attempts = policy.max_attempts.max(1);
    let mut last = None;
    for attempt in 1..=max_attempts {
        if token.is_cancelled() {
            return Err(RetryError::Cancelled {
                attempts: attempt - 1,
                last,
            });
        }
        match race(operation(attempt), token.cancelled()).await {
            Either::Left(Ok(value)) => return Ok(value),
            Either::Left(Err(error)) => last = Some(error),
            Either::Right(()) => {
                return Err(RetryError::Cancelled {
                    attempts: attempt,
                    last,
                })
            }
        }
        if attempt == max_attempts {
            break;
        }
        if let Either::Right(()) = race(sleep(policy.delay_after(attempt)), token.cancelled()).await
        {
            return Err(RetryError::Cancelled {
                attempts: attempt,
                last,
            });
        }
    }
    match last {
        Some(last) => Err(RetryError::Exhausted {
            attempts: max_attempts,
            last,
        }),
        None => Err(RetryError::Cancelled {
            attempts: max_attempts,
            last: None,
        }),
    }
}

/// Blocking form of [`retry_with_backoff`] for a worker thread (it uses
/// [`block_on`](crate::conductor::block_on), so not on the browser main thread).
pub fn retry_blocking<T, E>(
    policy: BackoffPolicy,
    token: CancellationToken,
    mut operation: impl FnMut(u32) -> Result<T, E>,
) -> Result<T, RetryError<E>> {
    crate::conductor::block_on(retry_with_backoff(policy, token, |attempt| {
        std::future::ready(operation(attempt))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conductor::TestRuntime;

    #[test]
    fn next_tick_keeps_the_phase_and_skips_missed_ticks() {
        let ms = Duration::from_millis;
        assert_eq!(next_tick(ms(100), ms(100), ms(100)), ms(200));
        assert_eq!(next_tick(ms(100), ms(100), ms(150)), ms(200));
        assert_eq!(next_tick(ms(100), ms(100), ms(450)), ms(500), "3 missed");
        assert_eq!(next_tick(ms(100), ms(100), ms(500)), ms(600));
        assert_eq!(next_tick(Duration::MAX, ms(1), ms(0)), Duration::MAX);
    }

    #[test]
    fn backoff_delays_grow_cap_and_jitter_deterministically() {
        let policy = BackoffPolicy {
            initial_delay: Duration::from_millis(100),
            factor: 2.0,
            max_delay: Duration::from_millis(500),
            max_attempts: 6,
            jitter: None,
        };
        let delays: Vec<u128> = (1..=5).map(|n| policy.delay_after(n).as_millis()).collect();
        assert_eq!(delays, vec![100, 200, 400, 500, 500]);
        assert_eq!(policy.delay_after(u32::MAX), Duration::from_millis(500));
        let jittered = BackoffPolicy {
            jitter: Some(Jitter {
                seed: 7,
                ratio: 0.5,
            }),
            ..policy
        };
        for n in 1..=5 {
            let d = jittered.delay_after(n);
            assert!(d <= policy.delay_after(n) && d >= policy.delay_after(n) / 2);
            assert_eq!(d, jittered.delay_after(n), "same seed, same delay");
        }
        let other = BackoffPolicy {
            jitter: Some(Jitter {
                seed: 8,
                ratio: 0.5,
            }),
            ..policy
        };
        assert_ne!(
            (1..=5).map(|n| other.delay_after(n)).collect::<Vec<_>>(),
            (1..=5).map(|n| jittered.delay_after(n)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn retry_respects_the_delays_and_the_attempt_limit() {
        let rt = TestRuntime::new();
        let policy = BackoffPolicy {
            initial_delay: Duration::from_millis(100),
            factor: 2.0,
            max_delay: Duration::from_secs(1),
            max_attempts: 4,
            jitter: None,
        };
        let clock = rt.clock();
        let mut started = Vec::new();
        let result: Result<(), _> = rt.block_on(retry_with_backoff(
            policy,
            CancellationToken::new(),
            |attempt| {
                started.push((attempt, clock.now().as_millis()));
                async move { Err::<(), _>(attempt) }
            },
        ));
        assert_eq!(
            result,
            Err(RetryError::Exhausted {
                attempts: 4,
                last: 4
            })
        );
        // Waits of 100, 200 and 400 ms between the four attempts.
        assert_eq!(started, vec![(1, 0), (2, 100), (3, 300), (4, 700)]);

        let mut calls = 0;
        let ok = rt.block_on(retry_with_backoff(
            policy,
            CancellationToken::new(),
            |attempt| {
                calls += 1;
                std::future::ready(if attempt < 3 {
                    Err("busy")
                } else {
                    Ok(attempt)
                })
            },
        ));
        assert_eq!((ok, calls), (Ok(3), 3));
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn retry_stops_when_cancelled_during_a_wait() {
        let rt = TestRuntime::new();
        let clock = rt.clock();
        let token = CancellationToken::new();
        let canceller = token.clone();
        let worker = std::thread::spawn(move || {
            let _guard = clock.enter();
            retry_blocking(BackoffPolicy::default(), canceller, |_| {
                Err::<(), _>("down")
            })
        });
        // The worker failed once and now waits 100 ms of virtual time.
        assert!(rt.clock().wait_for_sleepers(1, Duration::from_secs(5)));
        rt.advance(Duration::from_millis(50));
        token.cancel();
        assert_eq!(
            worker.join().ok(),
            Some(Err(RetryError::Cancelled {
                attempts: 1,
                last: Some("down")
            }))
        );
        assert_eq!(rt.now(), Duration::from_millis(50), "no time was skipped");
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn retry_blocking_waits_on_virtual_time_between_attempts() {
        let rt = TestRuntime::new();
        let clock = rt.clock();
        let (attempt_tx, attempt_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _guard = clock.enter();
            let policy = BackoffPolicy {
                max_attempts: 3,
                ..BackoffPolicy::default()
            };
            retry_blocking(policy, CancellationToken::new(), |attempt| {
                let _ = attempt_tx.send((attempt, crate::conductor::clock_now()));
                if attempt == 3 {
                    Ok(attempt)
                } else {
                    Err(())
                }
            })
        });
        let real = Duration::from_secs(5);
        assert_eq!(attempt_rx.recv_timeout(real), Ok((1, Duration::ZERO)));
        assert!(rt.clock().wait_for_sleepers(1, real));
        rt.advance(Duration::from_millis(99));
        assert!(attempt_rx.try_recv().is_err(), "not before the delay");
        rt.advance(Duration::from_millis(1));
        assert_eq!(
            attempt_rx.recv_timeout(real),
            Ok((2, Duration::from_millis(100)))
        );
        assert!(rt.clock().wait_for_sleepers(1, real));
        rt.advance(Duration::from_millis(200));
        assert_eq!(
            attempt_rx.recv_timeout(real),
            Ok((3, Duration::from_millis(300)))
        );
        assert_eq!(worker.join().ok(), Some(Ok(3)));
    }

    #[test]
    fn timeout_and_deadline_follow_the_virtual_clock() {
        let rt = TestRuntime::new();
        let deadline = Deadline::after(Duration::from_secs(5));
        assert_eq!(deadline.remaining(), Some(Duration::from_secs(5)));
        rt.advance(Duration::from_secs(5));
        assert!(deadline.is_expired());
        assert!(!Deadline::never().is_expired());
        assert_eq!(Deadline::after(Duration::MAX).remaining(), None);

        let slow = timeout(Duration::from_secs(1), sleep(Duration::from_secs(2)));
        assert_eq!(rt.block_on(slow), Err(Elapsed));
        assert_eq!(rt.now(), Duration::from_secs(6));
        let fast = timeout(Duration::from_secs(2), async { 7 });
        assert_eq!(rt.block_on(fast), Ok(7));
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn sleep_inside_block_on_parks_until_the_deadline() {
        let start = crate::conductor::clock_now();
        crate::conductor::block_on(sleep(Duration::from_millis(15)));
        assert!(crate::conductor::clock_now() - start >= Duration::from_millis(15));
        // Without any driver a sleep completes instead of hanging.
        let mut cx = Context::from_waker(Waker::noop());
        let mut lone = sleep(Duration::from_secs(60));
        assert!(Pin::new(&mut lone).poll(&mut cx).is_ready());
    }
}
