//! Orchestrated concurrency (the README of `iron-engine-runtime` has the Swift table and the examples).
//!
//! Orchestrated concurrency for Iron Engine UI, modeled on Swift's actors:
//!
//! | Swift              | Iron                                   | Purpose |
//! |--------------------|----------------------------------------|---------|
//! | `@MainActor`       | [`MainConductor`] + [`MainHandle`]     | Only the UI thread touches the UI; any thread *asks* it to. |
//! | `actor`            | [`Conductor`] + [`ConductorHandle`]    | State owned by one worker, one message at a time, no `Mutex` in user code. |
//! | `distributed actor`| `distributed` module (feature `distributed`, in-memory MVP) | Same handle across processes. |
//!
//! Building blocks: bounded [`Mailbox`] with an explicit [`Overflow`] policy,
//! one-shot [`Reply`] that is also a `Future`, cooperative
//! [`CancellationToken`], a tiny [`block_on`] executor and two background
//! executors chosen by the nature of the work ([`spawn_with`] +
//! [`Traits`]: [`TaskKind::Io`] for work that may block,
//! [`TaskKind::Compute`] for CPU-bound work). No third-party dependencies;
//! everything is `std`.
//!
//! The main conductor never runs jobs by itself: the host calls
//! [`MainConductor::drain`] from its event loop, with a budget, after the
//! coalesced wake notifier fires. That keeps UI work on the UI thread and
//! makes tests deterministic.

mod cancel;
mod clock;
pub mod compute;
#[allow(clippy::module_inception)]
mod conductor;
mod dedicated;
#[cfg(feature = "distributed")]
pub mod distributed;
mod executor;
mod group;
mod mailbox;
mod main_conductor;
pub mod operation;
mod pool;
pub mod queue;
mod registry;
mod reply;
mod running;
mod steal;
pub mod sync;
mod test_runtime;
pub mod timer;
mod timer_stats;

pub use cancel::{
    cancellation_stats, CancellationStats, CancellationToken, Cancelled, LateCancel, TaskHandle,
    TaskScope,
};
pub(crate) use clock::system_now;
pub use clock::{
    advance_time, freeze_time, now as clock_now, resume_time, set_clock, time_controlled,
    time_frozen, Clock, ClockFn, ClockGuard, VirtualClock,
};
pub use conductor::{Conductor, ConductorGuard, ConductorHandle};
#[cfg(not(target_arch = "wasm32"))]
pub use dedicated::run_on_stack;
pub use dedicated::{
    dedicated_names, dedicated_stats, spawn_dedicated, spawn_dedicated_with_stack, DedicatedStats,
};
pub use executor::{
    block_on, set_local_spawner, spawn_blocking, spawn_blocking_realtime, spawn_blocking_thread,
    spawn_local, LocalSpawner, LocalTask, NoLocalSpawner,
};
pub use group::{GroupError, GroupJoin, GroupResult, GroupTimeout, JoinNext, TaskGroup};
pub use mailbox::{Mailbox, MailboxError, MailboxStats, Overflow, RecvTimeoutError};
pub use main_conductor::{
    current_ui_poster, install_current_ui_poster, set_job_origin_tracking, Coalesced, DrainBudget,
    DrainReport, MainConductor, MainHandle, Priority, UiPoster, WakeNotifier, CLOCK_CHECK_INTERVAL,
    MAX_ITEMS_PER_LISTENER_RUN,
};
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub use pool::set_lone_watch;
#[doc(hidden)]
pub use pool::set_work_stealing;
pub use pool::{
    compute_threads, executor_stats, realtime_io_stats, spawn_with, spawn_with_main,
    spawn_with_token, work_stealing_stats, ExecutorStats, ExecutorsStats, SequenceKey, SpawnError,
    TaskKind, TaskPriority, Traits, WorkStealingStats, BACKGROUND_EVERY, COMPUTE_QUEUE_CAPACITY,
    COMPUTE_THREAD_NAME, IO_QUEUE_CAPACITY, IO_THREADS, IO_THREAD_NAME, REALTIME_IO_QUEUE_CAPACITY,
    REALTIME_IO_THREADS, REALTIME_IO_THREAD_NAME,
};
pub use pool::{
    cooperative_stats, has_yield_scheduler, set_yield_scheduler, yield_now, CooperativeStats,
    YieldNow, YieldScheduler, LONG_JOB_FAULT, SLICE_BUDGET,
};
#[cfg(not(target_arch = "wasm32"))]
pub use pool::{WATCH_THREAD_NAME, WATCH_TICK};
pub use registry::{conductors, ended_conductors, ConductorEnd, ConductorInfo, EndReason};
pub use reply::{Reply, ReplyError, ReplySender};
pub use running::{running_jobs, wait_for_cancelled_jobs, RunningJob};
pub use test_runtime::TestRuntime;
pub use timer::Deadline;

/// Locks a mutex, recovering the data if a panicking thread poisoned it.
/// Conductor state stays usable; the panic itself is reported where it happened.
pub(crate) fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Shared read of a `RwLock`, recovering the data if a writer panicked.
pub(crate) fn read<T>(lock: &std::sync::RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Exclusive write of a `RwLock`, recovering the data if a writer panicked.
pub(crate) fn write<T>(lock: &std::sync::RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
