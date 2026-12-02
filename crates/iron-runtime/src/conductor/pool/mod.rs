//! Executors by the nature of the task: one entry point,
//! [`spawn_with`], routes background work by its [`Traits`], like Chrome's
//! `base::ThreadPool` task traits, Kotlin's dispatchers or Swift's QoS.
//!
//! | Executor | Threads | For |
//! |---|---|---|
//! | Main ([`MainConductor`](crate::conductor::MainConductor)) | the UI thread | widgets, signals, anything that touches the UI |
//! | [`TaskKind::Io`] | up to [`IO_THREADS`] named [`IO_THREAD_NAME`] | work that may block: disk, persistence, telemetry upload |
//! | [`TaskKind::Io`] + [`Traits::realtime`] | up to [`REALTIME_IO_THREADS`] named [`REALTIME_IO_THREAD_NAME`], reserved | short blocking jobs with a deadline: the next audio block |
//! | [`TaskKind::Compute`] | [`compute_threads`] named [`COMPUTE_THREAD_NAME`] | CPU-bound work that never blocks: layout of a big document, curves, image kernels |
//!
//! Both pools are lazy (no thread before the first job), grow one thread at
//! a time while jobs wait and no worker is idle, park idle workers
//! (`thread::park`, woken one at a time without the pool lock; no
//! spinning, no periodic wake) and are never joined: a
//! process may exit while a job still runs, as with a detached thread.
//!
//! The compute pool also has a watch thread ([`WATCH_THREAD_NAME`]),
//! started by the first chain of jobs: a job that came from a worker's
//! deque and submits its continuation wakes nobody, since that worker takes
//! the continuation itself; the watch looks every [`WATCH_TICK`] while such
//! jobs are being submitted and wakes a worker for one that is left
//! waiting. With nothing queued it parks like the workers: nothing runs at
//! rest.
//!
//! Inside a pool:
//!
//! * [`TaskPriority::UserVisible`] jobs are taken before
//!   [`TaskPriority::Background`] ones; a waiting background job still runs
//!   after at most [`BACKGROUND_EVERY`] user-visible jobs (no starvation).
//! * Jobs with the same [`SequenceKey`] run one at a time, in submission
//!   order (Chrome's `SequencedTaskRunner`); different keys run in parallel;
//!   jobs without a key may run in any order.
//! * A panicking job is contained (`catch_unwind`): its reply resolves as
//!   [`ReplyError::Dropped`](crate::conductor::ReplyError::Dropped), its `then` runs
//!   and the worker goes on. A worker that dies anyway is replaced.
//! * The queue is bounded ([`IO_QUEUE_CAPACITY`], [`COMPUTE_QUEUE_CAPACITY`]
//!   jobs not yet started): a full queue refuses with [`SpawnError::Full`],
//!   nothing waits.
//!
//! On `wasm32` there are no threads: every job runs inline, on the calling
//! thread, and its reply is resolved when the call returns.
//!
//! # Work stealing
//!
//! Every worker also owns a deque. A user-visible job without a sequence
//! submitted *by a job running on a worker of the same pool* (fan-out: a
//! compute job that splits itself) goes to that worker's deque without
//! touching the pool lock. The owner pops its newest job first (LIFO, warm
//! cache); an idle worker steals the oldest one (FIFO) before it parks.
//! Everything else (submissions from other threads, background jobs,
//! sequenced jobs) goes through the shared queue exactly as before, so the
//! lanes, the anti-starvation rule (an owner also yields to the shared
//! queue after [`BACKGROUND_EVERY`] jobs of its own deque) and the
//! sequences are unchanged. Jobs in deques count toward the capacity; idle
//! workers still park after one bounded pass over the
//! deques. See [`work_stealing_stats`].
// wasm32 runs every job inline: the queue machinery is compiled but unused.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]
use crate::conductor::clock::Clock;
use crate::conductor::executor::Then;
use crate::conductor::timer_stats::LatenessHistogram;
use crate::conductor::{lock, CancellationToken, MailboxError, MainHandle, Reply, ReplySender};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

mod cooperative;
mod deque;
mod lanes;
mod queue;
#[cfg(not(target_arch = "wasm32"))]
mod sleepers;
mod spawn;
mod stats;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[allow(clippy::disallowed_types)]
mod tests;
#[cfg(not(target_arch = "wasm32"))]
mod watch;
#[cfg(not(target_arch = "wasm32"))]
mod worker;

#[cfg(not(target_arch = "wasm32"))]
use deque::*;
use queue::*;
#[cfg(not(target_arch = "wasm32"))]
use sleepers::*;
#[cfg(not(target_arch = "wasm32"))]
use watch::Watch;
#[cfg(not(target_arch = "wasm32"))]
pub use watch::{set_lone_watch, WATCH_THREAD_NAME, WATCH_TICK};
#[cfg(not(target_arch = "wasm32"))]
use worker::*;

pub use cooperative::{
    cooperative_stats, has_yield_scheduler, set_yield_scheduler, yield_now, CooperativeStats,
    YieldNow, YieldScheduler, LONG_JOB_FAULT, SLICE_BUDGET,
};
pub use deque::set_work_stealing;
pub use lanes::*;
pub use spawn::*;
pub use stats::*;

/// One executor: a bounded two-priority queue with sequences, served by up
/// to `config.threads` lazily created workers.
pub(crate) struct Pool {
    config: Config,
    clock: Clock,
    state: Mutex<State>,
    /// Idle workers, woken without the state lock (see `sleepers.rs`).
    #[cfg(not(target_arch = "wasm32"))]
    sleepers: Sleepers,
    #[cfg(not(target_arch = "wasm32"))]
    watch: Watch,
    /// One deque per worker slot (see "Work stealing" above).
    locals: Vec<Mutex<VecDeque<Task>>>,
    /// Jobs in the deques.
    local_len: AtomicUsize,
    /// Mirrors of `State::queued`, `State::idle` and `State::threads`, read
    /// without the lock by the deque fast path.
    queued_hint: AtomicUsize,
    idle_hint: AtomicUsize,
    threads_hint: AtomicUsize,
    /// Counters of the jobs that went through a deque.
    local_pushes: AtomicU64,
    local_running: AtomicUsize,
    local_completed: AtomicU64,
    local_panicked: AtomicU64,
    local_cancelled: AtomicU64,
    steals: AtomicU64,
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Pool {
    fn drop(&mut self) {
        self.watch.release();
    }
}

impl std::fmt::Debug for Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pool")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl Pool {
    /// A pool with no thread yet. `clock` times the queue waits.
    pub(crate) fn new(config: Config, clock: Clock) -> Arc<Self> {
        Arc::new(Self {
            config,
            clock,
            state: Mutex::new(State::new(config.threads)),
            #[cfg(not(target_arch = "wasm32"))]
            sleepers: Sleepers::new(config.threads),
            #[cfg(not(target_arch = "wasm32"))]
            watch: Watch::new(),
            locals: (0..config.threads)
                .map(|_| Mutex::new(VecDeque::new()))
                .collect(),
            local_len: AtomicUsize::new(0),
            queued_hint: AtomicUsize::new(0),
            idle_hint: AtomicUsize::new(0),
            threads_hint: AtomicUsize::new(0),
            local_pushes: AtomicU64::new(0),
            local_running: AtomicUsize::new(0),
            local_completed: AtomicU64::new(0),
            local_panicked: AtomicU64::new(0),
            local_cancelled: AtomicU64::new(0),
            steals: AtomicU64::new(0),
        })
    }

    /// Identity of this pool for the worker thread-local (its address).
    fn id(&self) -> usize {
        std::ptr::from_ref(self).addr()
    }

    pub(crate) fn stats(&self) -> ExecutorStats {
        let st = lock(&self.state);
        let local_queued = self.local_len.load(Ordering::SeqCst);
        let pushes = self.local_pushes.load(Ordering::Relaxed);
        ExecutorStats {
            kind: self.config.kind,
            max_threads: self.config.threads,
            threads: st.threads,
            queued: st.queued + local_queued,
            running: st.running + self.local_running.load(Ordering::SeqCst),
            submitted: st.submitted + pushes,
            completed: st.completed + self.local_completed.load(Ordering::Relaxed),
            panicked: st.panicked + self.local_panicked.load(Ordering::Relaxed),
            cancelled: st.cancelled + self.local_cancelled.load(Ordering::Relaxed),
            rejected: st.rejected,
            max_queue_depth: st.max_queue_depth.max(st.queued + local_queued),
            queue_wait: st.queue_wait,
        }
    }

    fn task(
        &self,
        priority: TaskPriority,
        sequence: Option<SequenceKey>,
        run: Run,
        enqueued: Option<Duration>,
    ) -> Task {
        Task {
            run,
            priority,
            sequence,
            enqueued,
            #[cfg(test)]
            die: false,
        }
    }

    /// Queues `run`, starting a worker if every live one is busy. A refused
    /// task is dropped after the lock is released (its `then` runs here).
    #[cfg(not(target_arch = "wasm32"))]
    fn submit(
        self: &Arc<Self>,
        priority: TaskPriority,
        sequence: Option<SequenceKey>,
        run: Run,
    ) -> Result<(), SpawnError> {
        // A job that stays in a deque is stamped only while the observer
        // records queue waits: the stamp is one clock read per job.
        let stamp = crate::observe::global()
            .is_enabled()
            .then(|| self.clock.now());
        let task = self.task(priority, sequence, run, stamp);
        let Err(mut task) = self.push_local(task) else {
            return Ok(());
        };
        task.enqueued.get_or_insert_with(|| self.clock.now());
        self.enqueue(task).map_err(|(error, task)| {
            drop(task);
            error
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn enqueue(self: &Arc<Self>, task: Task) -> Result<(), (SpawnError, Task)> {
        let kind = self.config.kind;
        let mut st = lock(&self.state);
        let in_deques = self.local_len.load(Ordering::SeqCst);
        if st.closed || st.queued + in_deques >= self.config.capacity {
            st.rejected += 1;
            return Err((SpawnError::Full(kind), task));
        }
        let waits_behind = task
            .sequence
            .as_ref()
            .is_some_and(|key| st.sequences.contains_key(key));
        let ready = st.ready() + usize::from(!waits_behind);
        if ready > st.idle
            && st.threads < self.config.threads
            && !self.start_worker(&mut st)
            && st.threads == 0
        {
            st.rejected += 1;
            return Err((SpawnError::NoThread(kind), task));
        }
        st.submitted += 1;
        st.queued += 1;
        self.queued_hint.store(st.queued, Ordering::SeqCst);
        st.max_queue_depth = st.max_queue_depth.max(st.queued + in_deques);
        match task.sequence.clone() {
            Some(key) if waits_behind => {
                if let Some(waiting) = st.sequences.get_mut(&key) {
                    waiting.push_back(task);
                }
                return Ok(());
            }
            Some(key) => {
                st.sequences.insert(key, VecDeque::new());
                st.push_ready(task);
            }
            None => st.push_ready(task),
        }
        drop(st);
        self.sleepers.wake_one();
        Ok(())
    }

    /// Starts one worker (called with the lock held, at most `threads` times
    /// per pool plus restarts). False if the system refused the thread.
    #[cfg(not(target_arch = "wasm32"))]
    fn start_worker(self: &Arc<Self>, st: &mut State) -> bool {
        let Some(slot) = st.free_slots.pop() else {
            return false;
        };
        let pool = self.clone();
        let started = std::thread::Builder::new()
            .name(self.config.name.to_owned())
            .spawn(move || worker(pool, slot))
            .is_ok();
        if started {
            st.threads += 1;
            self.threads_hint.store(st.threads, Ordering::SeqCst);
        } else {
            st.free_slots.push(slot);
        }
        started
    }

    /// `wasm32`: no threads. A `Compute` job goes to the cooperative
    /// queue, drained in slices between the page's own tasks (when the host
    /// installed a scheduler); an `Io` job, or any job without a scheduler,
    /// runs now on the calling thread. Either way a job longer than
    /// [`LONG_JOB_FAULT`] is recorded as a fault.
    #[cfg(target_arch = "wasm32")]
    fn submit(
        self: &Arc<Self>,
        priority: TaskPriority,
        sequence: Option<SequenceKey>,
        run: Run,
    ) -> Result<(), SpawnError> {
        let task = self.task(priority, sequence, run, Some(self.clock.now()));
        {
            let mut st = lock(&self.state);
            st.submitted += 1;
            st.running += 1;
            st.max_queue_depth = st.max_queue_depth.max(1);
        }
        let pool = self.clone();
        let enqueued = task.enqueued;
        let kind = self.config.kind;
        let run = task.run;
        let finish = move |outcome: Outcome| {
            let waited = waited_since(&pool.clock, enqueued);
            lock(&pool.state).record(outcome, waited);
        };
        let job: Box<dyn FnOnce()> = Box::new(move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
                .unwrap_or(Outcome::Panicked);
            finish(outcome);
        });
        let job = if kind == TaskKind::Compute {
            match cooperative::enqueue(job) {
                Ok(()) => return Ok(()),
                Err(job) => job,
            }
        } else {
            job
        };
        let name = match kind {
            TaskKind::Compute => "compute",
            TaskKind::Io => "io",
        };
        cooperative::timed(&self.clock, name, job);
        Ok(())
    }

    /// Lets the workers end once the queue is empty and refuses new jobs
    /// (private pools of the tests; the process-wide pools never close).
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn close(&self) {
        lock(&self.state).closed = true;
        self.sleepers.wake_all();
    }

    /// Queues a task whose worker dies outside the containment.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn submit_poison(self: &Arc<Self>) -> Result<(), SpawnError> {
        let mut task = self.task(
            TaskPriority::UserVisible,
            None,
            Box::new(|| Outcome::Completed),
            Some(self.clock.now()),
        );
        task.die = true;
        self.enqueue(task).map_err(|(error, _)| error)
    }
}
