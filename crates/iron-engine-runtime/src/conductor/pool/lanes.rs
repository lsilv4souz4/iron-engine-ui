//! Execution lanes: kind, priority, sequence and traits of each task.
use super::*;

/// Name of every thread of the I/O executor ([`TaskKind::Io`]).
pub const IO_THREAD_NAME: &str = "iron-io";

/// Threads of the I/O executor: blocking jobs (disk, persistence) on
/// different [`SequenceKey`]s overlap up to this many.
pub const IO_THREADS: usize = 4;

/// Jobs the I/O executor holds, not yet started, before it refuses with
/// [`SpawnError::Full`] (`ErrorKind::WouldBlock` from [`spawn_blocking`](crate::conductor::spawn_blocking)).
pub const IO_QUEUE_CAPACITY: usize = 1024;

/// Name of every thread of the real-time I/O lane ([`Traits::realtime`]).
pub const REALTIME_IO_THREAD_NAME: &str = "iron-io-rt";

/// Threads reserved for the real-time I/O lane ([`Traits::realtime`],
/// [`spawn_blocking_realtime`](crate::conductor::spawn_blocking_realtime)). Only that
/// lane uses them: ordinary I/O jobs never take them, however many wait.
pub const REALTIME_IO_THREADS: usize = 2;

/// Jobs the real-time I/O lane holds, not yet started, before it refuses
/// with [`SpawnError::Full`]. Smaller than [`IO_QUEUE_CAPACITY`]: a
/// real-time producer that is this far behind should drop work, not queue it.
pub const REALTIME_IO_QUEUE_CAPACITY: usize = 256;

/// Name of every thread of the compute executor ([`TaskKind::Compute`]).
pub const COMPUTE_THREAD_NAME: &str = "iron-compute";

/// Jobs the compute executor holds, not yet started, before it refuses with
/// [`SpawnError::Full`].
pub const COMPUTE_QUEUE_CAPACITY: usize = 4096;

/// Anti-starvation rule of both pools: while a [`TaskPriority::Background`]
/// job waits, at most this many [`TaskPriority::UserVisible`] jobs start
/// before it. Counted per pool, across its workers.
pub const BACKGROUND_EVERY: u32 = 16;

/// Threads of the compute executor: one less than the hardware threads (the
/// UI thread keeps a core), at least one.
pub fn compute_threads() -> usize {
    // Through the cached count (see `compute::parallelism`).
    crate::conductor::compute::parallelism()
        .saturating_sub(1)
        .max(1)
}

/// Which executor runs a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskKind {
    /// CPU-bound work that never blocks (no disk, no network, no lock held
    /// by another thread for long, no `recv` on a channel).
    Compute,
    /// Work that may block: disk, persistence, telemetry upload.
    Io,
}

impl TaskKind {
    /// `compute` or `io`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Compute => "compute",
            Self::Io => "io",
        }
    }
}

/// Order of jobs inside one executor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TaskPriority {
    /// The user waits for the result (a thumbnail on screen, a search the
    /// user typed). Taken first.
    #[default]
    UserVisible,
    /// Nobody waits (prefetch, indexing, cache warm-up). Runs when no
    /// user-visible job waits, and after every [`BACKGROUND_EVERY`]
    /// user-visible jobs otherwise.
    Background,
}

/// Name of a sequence: jobs with the same key run one at a time, in
/// submission order, on any worker of their executor.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SequenceKey(Arc<str>);

impl SequenceKey {
    /// A key named `name` (for example the resource it protects).
    pub fn new(name: impl Into<Arc<str>>) -> Self {
        Self(name.into())
    }
    /// The name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SequenceKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SequenceKey({:?})", &*self.0)
    }
}

impl From<&str> for SequenceKey {
    fn from(name: &str) -> Self {
        Self::new(name)
    }
}

impl From<String> for SequenceKey {
    fn from(name: String) -> Self {
        Self::new(name)
    }
}

/// What a background job is: which executor, which priority, which
/// sequence. Built with [`Traits::compute`] or [`Traits::io`] and the
/// builders.
///
/// ```
/// use iron_engine_runtime::conductor::{TaskKind, TaskPriority, Traits};
///
/// let save = Traits::io().serial("docking-layout");
/// assert_eq!(save.kind(), TaskKind::Io);
/// let prefetch = Traits::compute().background();
/// assert_eq!(prefetch.priority(), TaskPriority::Background);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Traits {
    pub(super) kind: TaskKind,
    pub(super) priority: TaskPriority,
    pub(super) sequence: Option<SequenceKey>,
    pub(super) realtime: bool,
}

impl Traits {
    /// CPU-bound work on the compute pool, user-visible, no sequence.
    pub fn compute() -> Self {
        Self::of(TaskKind::Compute)
    }
    /// Work that may block on the I/O pool, user-visible, no sequence.
    pub fn io() -> Self {
        Self::of(TaskKind::Io)
    }
    /// `kind`, user-visible, no sequence.
    pub fn of(kind: TaskKind) -> Self {
        Self {
            kind,
            priority: TaskPriority::UserVisible,
            sequence: None,
            realtime: false,
        }
    }
    /// [`TaskPriority::Background`].
    pub fn background(self) -> Self {
        self.with_priority(TaskPriority::Background)
    }
    /// [`TaskPriority::UserVisible`] (the default).
    pub fn user_visible(self) -> Self {
        self.with_priority(TaskPriority::UserVisible)
    }
    /// The given priority.
    pub fn with_priority(mut self, priority: TaskPriority) -> Self {
        self.priority = priority;
        self
    }
    /// Runs in the sequence `key`: one job of the key at a time, in
    /// submission order.
    pub fn serial(mut self, key: impl Into<SequenceKey>) -> Self {
        self.sequence = Some(key.into());
        self
    }
    /// Runs on the real-time I/O lane: [`REALTIME_IO_THREADS`] threads named
    /// [`REALTIME_IO_THREAD_NAME`], reserved for it, so the job never waits
    /// behind ordinary I/O work (thumbnails, waveforms, scene detection)
    /// even when every one of the [`IO_THREADS`] threads is busy. Implies
    /// [`TaskKind::Io`]. Sequences, priorities, cancellation and the bounded
    /// queue ([`REALTIME_IO_QUEUE_CAPACITY`]) work as on the I/O executor;
    /// the reserved threads are shared by every real-time sequence and are
    /// created on the first real-time job.
    ///
    /// Use it only for short jobs with a deadline measured in frames or
    /// audio blocks, such as reading the next block of an audio stream that
    /// must reach the device before its queue runs dry. Anything that may
    /// take long (a whole file, a network call) belongs on the ordinary
    /// lane: a long job here delays every other real-time sequence.
    ///
    /// ```
    /// use iron_engine_runtime::conductor::{TaskKind, Traits};
    ///
    /// let prefetch = Traits::io().realtime().serial("audio-prefetch-1");
    /// assert!(prefetch.is_realtime());
    /// assert_eq!(prefetch.kind(), TaskKind::Io);
    /// ```
    pub fn realtime(mut self) -> Self {
        self.kind = TaskKind::Io;
        self.realtime = true;
        self
    }
    /// True for jobs of the real-time I/O lane ([`Traits::realtime`]).
    pub fn is_realtime(&self) -> bool {
        self.realtime
    }
    /// Executor.
    pub fn kind(&self) -> TaskKind {
        self.kind
    }
    /// Priority.
    pub fn priority(&self) -> TaskPriority {
        self.priority
    }
    /// Sequence, if any.
    pub fn sequence(&self) -> Option<&SequenceKey> {
        self.sequence.as_ref()
    }
}
