//! Deterministic runtime for tests: virtual time that moves only on request.
use crate::conductor::clock::{ClockGuard, VirtualClock};
use crate::conductor::{DrainBudget, DrainReport, MainConductor};
use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;
use std::time::Duration;

/// A [`VirtualClock`] entered on the current thread for the runtime's
/// lifetime, plus helpers to drive timers without real waiting.
///
/// Everything created on this thread while the runtime lives (a
/// [`MainConductor`], a [`Conductor`](crate::conductor::Conductor), a
/// [`Deadline`](crate::conductor::timer::Deadline), a [`sleep`](crate::conductor::timer::sleep), a
/// `recv_timeout`) counts with the virtual clock. Other threads join it with
/// `rt.clock().enter()`. Dropping the runtime restores the thread's clock, so
/// tests never see each other's time.
///
/// ```
/// use iron_engine_runtime::conductor::{DrainBudget, MainConductor, TestRuntime};
/// use std::time::Duration;
///
/// let rt = TestRuntime::new();
/// let main = MainConductor::<Vec<&str>>::new(16);
/// let _timer = main.handle().run_after(Duration::from_secs(2), |log| log.push("fired"))?;
/// let mut log = Vec::new();
/// rt.advance_and_drain(&main, &mut log, Duration::from_millis(1_999));
/// assert!(log.is_empty());
/// rt.advance_and_drain(&main, &mut log, Duration::from_millis(1));
/// assert_eq!(log, ["fired"]);
/// assert_eq!(main.next_deadline(), None);
/// # Ok::<(), iron_engine_runtime::conductor::MailboxError>(())
/// ```
#[derive(Debug)]
pub struct TestRuntime {
    clock: VirtualClock,
    _guard: ClockGuard,
}

impl Default for TestRuntime {
    fn default() -> Self {
        Self::new()
    }
}

struct Flag {
    woken: AtomicBool,
    thread: Thread,
}
impl Wake for Flag {
    fn wake(self: Arc<Self>) {
        self.woken.store(true, Ordering::SeqCst);
        self.thread.unpark();
    }
}

impl TestRuntime {
    /// Virtual time zero, entered on this thread.
    pub fn new() -> Self {
        let clock = VirtualClock::new();
        let guard = clock.enter();
        Self {
            clock,
            _guard: guard,
        }
    }
    /// The virtual clock (clone it into worker threads and `enter` it there).
    pub fn clock(&self) -> VirtualClock {
        self.clock.clone()
    }
    /// Runs every [`compute`](crate::conductor::compute) scope started on this thread
    /// on this thread alone, tasks in spawn order, until the guard drops:
    /// fork-join code becomes deterministic (same results as in parallel).
    pub fn sequential_compute(&self) -> crate::conductor::compute::ThreadLimit {
        crate::conductor::compute::limit_threads(1)
    }
    /// Current virtual time.
    pub fn now(&self) -> Duration {
        self.clock.now()
    }
    /// Moves time forward, waking the waiters it reaches.
    pub fn advance(&self, step: Duration) {
        self.clock.advance(step);
    }
    /// Moves time forward, then drains `main` (due timers, listeners and
    /// jobs) like the host does after a wake-up.
    pub fn advance_and_drain<C: ?Sized + 'static>(
        &self,
        main: &MainConductor<C>,
        ctx: &mut C,
        step: Duration,
    ) -> DrainReport {
        self.clock.advance(step);
        main.drain_until_idle(
            ctx,
            DrainBudget {
                max_jobs: usize::MAX,
                max_time: Duration::MAX,
            },
        )
    }
    /// Runs `future` to completion on this thread. Whenever it is pending
    /// and nothing woke it, time jumps to the earliest registered deadline
    /// (a sleep, a timed receive on any thread), so a test of "retry after
    /// 30 s" finishes at once. With no deadline registered it parks until
    /// another thread wakes it.
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        let flag = Arc::new(Flag {
            woken: AtomicBool::new(false),
            thread: std::thread::current(),
        });
        let waker = Waker::from(flag.clone());
        let mut cx = Context::from_waker(&waker);
        let mut future = pin!(future);
        loop {
            if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
                return output;
            }
            if flag.woken.swap(false, Ordering::SeqCst) {
                continue;
            }
            if let Some(next) = self.clock.next_deadline() {
                self.clock.advance_to(next);
                continue;
            }
            std::thread::park_timeout(Duration::from_millis(10));
        }
    }
}
