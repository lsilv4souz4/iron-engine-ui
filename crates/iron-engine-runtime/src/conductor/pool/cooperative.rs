//! The cooperative executor of the web. `wasm32` has no threads,
//! so a `Compute` job cannot run beside the page: instead of running it the
//! moment it is submitted (and freezing the frame that submitted it), the
//! pool queues it here and the browser drains the queue in slices of at
//! most [`SLICE_BUDGET`] between its own tasks, through a scheduler the
//! host installs ([`set_yield_scheduler`]: `setTimeout(0)` on the page). A
//! job that takes longer than [`LONG_JOB_FAULT`] is a fault
//! (`web-long-job`): split it, or move it to an `async` task that calls
//! [`yield_now`] between steps.
//!
//! The module is portable so its tests run natively with a fake scheduler;
//! only the `wasm32` pool submits through it.
// Natively only the tests reach the queue: the pool has threads.
#![cfg_attr(not(any(target_arch = "wasm32", test)), allow(dead_code))]

use crate::conductor::clock::Clock;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;
use std::task::{Context, Poll};
use std::time::Duration;

/// Longest run of queued jobs before the executor gives the page a turn.
pub const SLICE_BUDGET: Duration = Duration::from_millis(4);
/// A single job longer than this is recorded as a fault.
pub const LONG_JOB_FAULT: Duration = Duration::from_millis(16);

/// Schedules `callback` to run later on the page's event loop, after the
/// browser had its turn (the host installs `setTimeout(0)`).
pub type YieldScheduler = fn(Box<dyn FnOnce()>);

static SCHEDULER: OnceLock<YieldScheduler> = OnceLock::new();

/// Installs the process-wide [`YieldScheduler`]. Only the first call wins;
/// the rejected scheduler is returned.
pub fn set_yield_scheduler(scheduler: YieldScheduler) -> Result<(), YieldScheduler> {
    SCHEDULER.set(scheduler)
}

/// Whether a scheduler is installed (without one, jobs run inline).
pub fn has_yield_scheduler() -> bool {
    SCHEDULER.get().is_some()
}

type Job = Box<dyn FnOnce()>;

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    /// A drain is already scheduled.
    armed: bool,
    slices: u64,
    run: u64,
}

iron_thread_store::thread_store! {
    static QUEUE: RefCell<Queue> = RefCell::new(Queue::default());
    /// Where the job running now was written (its closure's type name), so
    /// a `web-long-job` fault names the code to split.
    static ORIGIN: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
}

/// Records where the job about to run comes from; [`timed`] puts it in the
/// fault. The pool calls it at the start of every job.
pub(crate) fn note_origin(origin: &'static str) {
    ORIGIN.with(|o| o.set(origin));
}

/// Snapshot of the cooperative queue: jobs waiting, slices run so far and
/// jobs run so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CooperativeStats {
    /// Jobs queued and not yet run.
    pub queued: usize,
    /// Drains the scheduler ran.
    pub slices: u64,
    /// Jobs run through the queue.
    pub run: u64,
}

/// Current numbers of the calling thread's queue.
pub fn cooperative_stats() -> CooperativeStats {
    QUEUE.with(|q| {
        let q = q.borrow();
        CooperativeStats {
            queued: q.jobs.len(),
            slices: q.slices,
            run: q.run,
        }
    })
}

/// Queues `job` for the next slice. Returns `false`, with the job handed
/// back untouched, when no scheduler is installed: the caller runs it inline.
pub(crate) fn enqueue(job: Job) -> Result<(), Job> {
    let Some(scheduler) = SCHEDULER.get() else {
        return Err(job);
    };
    let arm = QUEUE.with(|q| {
        let mut q = q.borrow_mut();
        q.jobs.push_back(job);
        !std::mem::replace(&mut q.armed, true)
    });
    if arm {
        scheduler(Box::new(drain));
    }
    Ok(())
}

/// One slice: runs queued jobs until the budget is spent, then hands the
/// rest to the next turn.
fn drain() {
    let clock = Clock::current();
    let start = clock.now();
    QUEUE.with(|q| q.borrow_mut().slices += 1);
    loop {
        let next = QUEUE.with(|q| q.borrow_mut().jobs.pop_front());
        let Some(job) = next else {
            QUEUE.with(|q| q.borrow_mut().armed = false);
            return;
        };
        timed(&clock, "compute", job);
        QUEUE.with(|q| q.borrow_mut().run += 1);
        if clock.now().saturating_sub(start) >= SLICE_BUDGET {
            break;
        }
    }
    let more = QUEUE.with(|q| !q.borrow().jobs.is_empty());
    if more {
        if let Some(scheduler) = SCHEDULER.get() {
            scheduler(Box::new(drain));
            return;
        }
    }
    QUEUE.with(|q| q.borrow_mut().armed = false);
}

/// Runs `job` now and records a `web-long-job` fault when it took longer
/// than [`LONG_JOB_FAULT`]. The pool uses it for the jobs it runs inline
/// (`Io`, and `Compute` without a scheduler) and the slices use it too.
pub(crate) fn timed(clock: &Clock, kind: &str, job: Job) {
    let start = clock.now();
    // A job timed inside another one keeps the outer job's origin intact.
    let outer = ORIGIN.with(|o| o.replace(""));
    job();
    let took = clock.now().saturating_sub(start);
    let origin = ORIGIN.with(|o| o.replace(outer));
    if took > LONG_JOB_FAULT {
        let from = if origin.is_empty() {
            String::new()
        } else {
            format!(" ({origin})")
        };
        crate::observe::record_fault(
            "web-long-job",
            format!(
                "a {kind} job{from} held the page for {} ms (limit {} ms): split it or yield_now() between steps",
                took.as_millis(),
                LONG_JOB_FAULT.as_millis()
            ),
        );
    }
}

/// A future that gives the page one turn: pending on its first poll (the
/// scheduler wakes it after the browser ran), ready on the next. Long
/// `async` jobs on `spawn_local` call it between steps. Without a scheduler
/// it is ready at once.
pub fn yield_now() -> YieldNow {
    YieldNow { yielded: false }
}

/// The future of [`yield_now`].
#[derive(Debug)]
#[must_use = "futures do nothing unless polled"]
pub struct YieldNow {
    yielded: bool,
}

impl Future for YieldNow {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.yielded {
            return Poll::Ready(());
        }
        let Some(scheduler) = SCHEDULER.get() else {
            return Poll::Ready(());
        };
        self.yielded = true;
        let waker = cx.waker().clone();
        scheduler(Box::new(move || waker.wake()));
        Poll::Pending
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::conductor::clock::VirtualClock;
    use std::sync::Mutex;

    // The tests share the process-wide scheduler slot: the fake one parks
    // callbacks here and the test runs them by hand.
    static LOCK: Mutex<()> = Mutex::new(());
    iron_thread_store::thread_store! {
        static PENDING: RefCell<Vec<Job>> = const { RefCell::new(Vec::new()) };
    }

    fn fake(job: Job) {
        PENDING.with(|p| p.borrow_mut().push(job));
    }

    fn run_pending() -> usize {
        let jobs: Vec<Job> = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
        let n = jobs.len();
        for job in jobs {
            job();
        }
        n
    }

    fn install() {
        let _ = set_yield_scheduler(fake);
    }

    #[test]
    fn slices_stop_at_the_budget_and_continue_on_the_next_turn() {
        let _serial = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        install();
        let clock = VirtualClock::new();
        let _guard = clock.enter();
        let ran = std::rc::Rc::new(RefCell::new(Vec::new()));
        for i in 0..3 {
            let (ran, clock) = (ran.clone(), clock.clone());
            enqueue(Box::new(move || {
                clock.advance(Duration::from_millis(3));
                ran.borrow_mut().push(i);
            }))
            .ok()
            .expect("a scheduler is installed");
        }
        assert_eq!(cooperative_stats().queued, 3);
        // One drain was armed; it runs two jobs (3 + 3 ms >= 4 ms) and re-arms.
        assert_eq!(run_pending(), 1);
        assert_eq!(*ran.borrow(), vec![0, 1]);
        assert_eq!(cooperative_stats().queued, 1);
        assert_eq!(run_pending(), 1);
        assert_eq!(*ran.borrow(), vec![0, 1, 2]);
        assert_eq!(run_pending(), 0, "nothing left to schedule");
        let stats = cooperative_stats();
        assert_eq!((stats.queued, stats.slices >= 2), (0, true));
    }

    #[test]
    fn a_long_job_is_a_fault() {
        let _serial = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let clock = VirtualClock::new();
        let _guard = clock.enter();
        let before = crate::observe::faults().len();
        let c = clock.clone();
        timed(
            &Clock::current(),
            "io",
            Box::new(move || c.advance(Duration::from_millis(20))),
        );
        let faults = crate::observe::faults();
        assert_eq!(faults.len(), before + 1);
        assert!(faults.last().is_some_and(|f| f.kind == "web-long-job"));
        let c = clock.clone();
        timed(
            &Clock::current(),
            "compute",
            Box::new(move || {
                note_origin("my_crate::decode::{{closure}}");
                c.advance(Duration::from_millis(20));
            }),
        );
        let last = crate::observe::faults().pop();
        assert!(
            last.is_some_and(|f| f.message.contains("(my_crate::decode::{{closure}})")),
            "the fault names where the job was written"
        );
        // A short job timed inside a long one does not erase its origin.
        let c = clock.clone();
        timed(
            &Clock::current(),
            "compute",
            Box::new(move || {
                note_origin("my_crate::outer::{{closure}}");
                let inner = c.clone();
                timed(
                    &Clock::current(),
                    "io",
                    Box::new(move || {
                        note_origin("my_crate::inner::{{closure}}");
                        inner.advance(Duration::from_millis(1));
                    }),
                );
                c.advance(Duration::from_millis(20));
            }),
        );
        let last = crate::observe::faults().pop();
        assert!(
            last.is_some_and(|f| f.message.contains("(my_crate::outer::{{closure}})")),
            "the outer job keeps its origin"
        );
        let c = clock.clone();
        timed(
            &Clock::current(),
            "io",
            Box::new(move || c.advance(Duration::from_millis(2))),
        );
        assert_eq!(
            crate::observe::faults().len(),
            before + 3,
            "a short job is fine"
        );
    }

    #[test]
    fn yield_now_waits_one_turn() {
        let _serial = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        install();
        let woken = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        struct Flag(std::sync::Arc<std::sync::atomic::AtomicBool>);
        impl std::task::Wake for Flag {
            fn wake(self: std::sync::Arc<Self>) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let waker = std::task::Waker::from(std::sync::Arc::new(Flag(woken.clone())));
        let mut cx = Context::from_waker(&waker);
        let mut future = yield_now();
        assert!(Pin::new(&mut future).poll(&mut cx).is_pending());
        assert!(!woken.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(run_pending(), 1);
        assert!(woken.load(std::sync::atomic::Ordering::SeqCst));
        assert!(Pin::new(&mut future).poll(&mut cx).is_ready());
    }
}
