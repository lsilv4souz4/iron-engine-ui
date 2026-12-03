//! Statistics of the executors and of work stealing.
use super::*;

/// Counters of the per-worker deques of one executor since the process
/// started (see the module's "Work stealing").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkStealingStats {
    /// Jobs a worker pushed to its own deque instead of the shared queue.
    pub local_pushes: u64,
    /// Jobs taken from another worker's deque.
    pub steals: u64,
    /// Jobs of a deque that panicked (contained like any job).
    pub local_panicked: u64,
    /// Jobs in deques now (they also count in [`ExecutorStats::queued`]).
    pub local_queued: usize,
}

/// [`WorkStealingStats`] of the I/O and compute executors. Starts no thread.
pub fn work_stealing_stats() -> (WorkStealingStats, WorkStealingStats) {
    let stats = |kind: TaskKind| {
        global_slot(kind)
            .get()
            .map_or_else(WorkStealingStats::default, |pool| pool.stealing_stats())
    };
    (stats(TaskKind::Io), stats(TaskKind::Compute))
}

/// Counters of one executor since the process started. Reading them takes
/// the pool's lock once; nothing is recorded while the pool is idle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutorStats {
    /// Which executor.
    pub kind: TaskKind,
    /// Most threads it will create.
    pub max_threads: usize,
    /// Threads alive now (0 before the first job: the pools are lazy).
    pub threads: usize,
    /// Jobs accepted and not started yet (includes jobs waiting behind
    /// their sequence).
    pub queued: usize,
    /// Jobs running now.
    pub running: usize,
    /// Jobs accepted.
    pub submitted: u64,
    /// Jobs that ran to the end.
    pub completed: u64,
    /// Jobs (or their `then`) that panicked; the worker went on.
    pub panicked: u64,
    /// Jobs skipped because their token was cancelled before they started.
    pub cancelled: u64,
    /// Jobs refused ([`SpawnError`]).
    pub rejected: u64,
    /// Largest `queued` seen.
    pub max_queue_depth: usize,
    /// Time from submission to start, per job (fixed histogram, see
    /// [`LatenessHistogram`]). A sequenced job's wait includes the time it
    /// waited behind its sequence. Jobs a worker submits to its own pool
    /// stay in that worker's deque and are not counted here; their wait
    /// reaches the observer, for the jobs submitted while it records.
    pub queue_wait: LatenessHistogram,
}

impl ExecutorStats {
    pub(super) fn empty(kind: TaskKind, max_threads: usize) -> Self {
        Self {
            kind,
            max_threads,
            threads: 0,
            queued: 0,
            running: 0,
            submitted: 0,
            completed: 0,
            panicked: 0,
            cancelled: 0,
            rejected: 0,
            max_queue_depth: 0,
            queue_wait: LatenessHistogram::default(),
        }
    }
    /// Median queue wait (`None` before the first job started).
    pub fn queue_wait_p50(&self) -> Option<Duration> {
        self.queue_wait.percentile(50.0)
    }
    /// 95th percentile of the queue wait.
    pub fn queue_wait_p95(&self) -> Option<Duration> {
        self.queue_wait.percentile(95.0)
    }
}

/// [`ExecutorStats`] of both background executors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutorsStats {
    /// The I/O executor.
    pub io: ExecutorStats,
    /// The compute executor.
    pub compute: ExecutorStats,
    /// The real-time I/O lane ([`realtime_io_stats`]).
    pub realtime_io: ExecutorStats,
    /// The threads of their own ([`dedicated_stats`](crate::conductor::dedicated_stats)).
    pub dedicated: crate::conductor::DedicatedStats,
}

/// Counters of the real-time I/O lane ([`Traits::realtime`]), with
/// [`ExecutorStats::kind`] [`TaskKind::Io`] and
/// [`ExecutorStats::max_threads`] [`REALTIME_IO_THREADS`]. Does not start
/// any thread; `threads` stays 0 until the first real-time job.
pub fn realtime_io_stats() -> ExecutorStats {
    realtime_slot().get().map_or_else(
        || ExecutorStats::empty(TaskKind::Io, REALTIME_IO_THREADS),
        |pool| pool.stats(),
    )
}

/// Counters of the I/O and compute executors (for telemetry and probes).
/// Does not start any thread.
pub fn executor_stats() -> ExecutorsStats {
    let stats = |kind: TaskKind| {
        global_slot(kind).get().map_or_else(
            || ExecutorStats::empty(kind, config(kind).threads),
            |pool| pool.stats(),
        )
    };
    ExecutorsStats {
        io: stats(TaskKind::Io),
        compute: stats(TaskKind::Compute),
        realtime_io: realtime_io_stats(),
        dedicated: crate::conductor::dedicated_stats(),
    }
}
