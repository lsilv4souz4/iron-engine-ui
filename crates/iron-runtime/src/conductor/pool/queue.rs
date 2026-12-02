//! Shared queue: tasks, configuration, global pools and queue state.
use super::*;

/// How one job ended, for the counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    Completed,
    Panicked,
    Cancelled,
}

/// Time a job waited since its stamp; zero without one.
pub(super) fn waited_since(clock: &Clock, enqueued: Option<Duration>) -> Duration {
    enqueued.map_or(Duration::ZERO, |at| clock.now().saturating_sub(at))
}

pub(super) type Run = Box<dyn FnOnce() -> Outcome + Send>;

pub(super) struct Task {
    pub(super) run: Run,
    pub(super) priority: TaskPriority,
    pub(super) sequence: Option<SequenceKey>,
    /// When the job was queued; `None` for a deque job submitted while the
    /// observer was off (nothing reads its wait).
    pub(super) enqueued: Option<Duration>,
    /// Test hook: the worker that takes this task dies outside the
    /// containment, to exercise the restart.
    #[cfg(test)]
    pub(super) die: bool,
}

/// Fixed shape of one pool.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Config {
    pub(crate) kind: TaskKind,
    pub(crate) name: &'static str,
    pub(crate) threads: usize,
    pub(crate) capacity: usize,
}

pub(super) fn config(kind: TaskKind) -> Config {
    match kind {
        TaskKind::Io => Config {
            kind,
            name: IO_THREAD_NAME,
            threads: IO_THREADS,
            capacity: IO_QUEUE_CAPACITY,
        },
        TaskKind::Compute => Config {
            kind,
            name: COMPUTE_THREAD_NAME,
            threads: compute_threads(),
            capacity: COMPUTE_QUEUE_CAPACITY,
        },
    }
}

/// Shape of the real-time I/O lane ([`Traits::realtime`]).
pub(super) fn realtime_config() -> Config {
    Config {
        kind: TaskKind::Io,
        name: REALTIME_IO_THREAD_NAME,
        threads: REALTIME_IO_THREADS,
        capacity: REALTIME_IO_QUEUE_CAPACITY,
    }
}

pub(super) fn realtime_slot() -> &'static OnceLock<Arc<Pool>> {
    static REALTIME_IO: OnceLock<Arc<Pool>> = OnceLock::new();
    &REALTIME_IO
}

/// The process-wide pool that serves `traits`: the real-time I/O lane, or
/// the executor of its kind. Creating it starts no thread.
pub(super) fn global_for(traits: &Traits) -> &'static Arc<Pool> {
    if traits.realtime {
        realtime_slot().get_or_init(|| Pool::new(realtime_config(), Clock::System))
    } else {
        global(traits.kind)
    }
}

pub(super) fn global_slot(kind: TaskKind) -> &'static OnceLock<Arc<Pool>> {
    static IO: OnceLock<Arc<Pool>> = OnceLock::new();
    static COMPUTE: OnceLock<Arc<Pool>> = OnceLock::new();
    match kind {
        TaskKind::Io => &IO,
        TaskKind::Compute => &COMPUTE,
    }
}

/// The process-wide pool of `kind`. Creating it starts no thread. Its clock
/// is always the system clock, whichever thread (or test runtime) used it
/// first.
pub(super) fn global(kind: TaskKind) -> &'static Arc<Pool> {
    global_slot(kind).get_or_init(|| Pool::new(config(kind), Clock::System))
}

pub(super) struct State {
    pub(super) user_visible: VecDeque<Task>,
    pub(super) background: VecDeque<Task>,
    /// One entry per sequence with a job running or ready: the jobs of that
    /// key waiting behind it, in order.
    pub(super) sequences: HashMap<SequenceKey, VecDeque<Task>>,
    /// Jobs accepted and not started (ready or waiting behind a sequence).
    pub(super) queued: usize,
    /// User-visible jobs started while a background job waited.
    pub(super) streak: u32,
    pub(super) threads: usize,
    pub(super) idle: usize,
    pub(super) running: usize,
    pub(super) closed: bool,
    pub(super) submitted: u64,
    pub(super) completed: u64,
    pub(super) panicked: u64,
    pub(super) cancelled: u64,
    pub(super) rejected: u64,
    pub(super) max_queue_depth: usize,
    pub(super) queue_wait: LatenessHistogram,
    /// Deque slots not held by a live worker.
    pub(super) free_slots: Vec<usize>,
}

impl State {
    pub(super) fn new(threads: usize) -> Self {
        Self {
            free_slots: (0..threads).rev().collect(),
            user_visible: VecDeque::new(),
            background: VecDeque::new(),
            sequences: HashMap::new(),
            queued: 0,
            streak: 0,
            threads: 0,
            idle: 0,
            running: 0,
            closed: false,
            submitted: 0,
            completed: 0,
            panicked: 0,
            cancelled: 0,
            rejected: 0,
            max_queue_depth: 0,
            queue_wait: LatenessHistogram::default(),
        }
    }
    pub(super) fn ready(&self) -> usize {
        self.user_visible.len() + self.background.len()
    }
    pub(super) fn push_ready(&mut self, task: Task) {
        match task.priority {
            TaskPriority::UserVisible => self.user_visible.push_back(task),
            TaskPriority::Background => self.background.push_back(task),
        }
    }
    /// Next job to start: user-visible first, a background one after
    /// [`BACKGROUND_EVERY`] user-visible ones while it waits.
    pub(super) fn pick(&mut self) -> Option<Task> {
        let background_waits = !self.background.is_empty();
        let task = if background_waits
            && (self.user_visible.is_empty() || self.streak >= BACKGROUND_EVERY)
        {
            self.streak = 0;
            self.background.pop_front()
        } else {
            let task = self.user_visible.pop_front();
            self.streak = if background_waits {
                self.streak.saturating_add(1)
            } else {
                0
            };
            task
        }?;
        self.queued = self.queued.saturating_sub(1);
        self.running += 1;
        Some(task)
    }
    /// The job of `key` ended: its next waiting job becomes ready. True when
    /// one did.
    pub(super) fn advance(&mut self, key: &SequenceKey) -> bool {
        let next = self.sequences.get_mut(key).and_then(VecDeque::pop_front);
        match next {
            Some(task) => {
                self.push_ready(task);
                true
            }
            None => {
                self.sequences.remove(key);
                false
            }
        }
    }
    pub(super) fn record(&mut self, outcome: Outcome, waited: Duration) {
        self.running = self.running.saturating_sub(1);
        self.queue_wait.record(waited);
        match outcome {
            Outcome::Completed => self.completed += 1,
            Outcome::Panicked => self.panicked += 1,
            Outcome::Cancelled => self.cancelled += 1,
        }
    }
}
