//! Fork-join parallelism for CPU-bound work on borrowed data, rayon-style:
//! [`scope`], [`join`] and the slice helpers [`par_chunks`],
//! [`par_chunks_mut`], [`par_map`], [`par_for_each`] and [`par_sort_by`].
//!
//! ```
//! use iron_engine_runtime::conductor::compute;
//!
//! let data: Vec<u64> = (0..100_000).collect();
//! let (left, right) = data.split_at(data.len() / 2);
//! let (a, b) = compute::join(|| left.iter().sum::<u64>(), || right.iter().sum::<u64>())?;
//! assert_eq!(a + b, data.iter().sum::<u64>());
//!
//! let squares = compute::par_map(&data, 4_096, |x| x * x)?;
//! assert_eq!(squares.get(3), Some(&9));
//!
//! let mut words = vec!["pear", "fig", "apple", "kiwi"];
//! compute::par_sort_by(&mut words, 1, |a, b| a.len().cmp(&b.len()))?;
//! assert_eq!(words, ["fig", "pear", "kiwi", "apple"], "stable");
//! # Ok::<(), compute::TaskPanicked>(())
//! ```
//!
//! # How it runs
//!
//! Tasks borrow the caller's data, so they cannot enter the process-wide
//! [`TaskKind::Compute`](crate::conductor::TaskKind::Compute) pool (its jobs are
//! `'static`, and erasing a lifetime needs `unsafe`, which this crate
//! forbids). A scope instead lends itself *helper threads* through
//! [`std::thread::scope`]: they are started lazily (one per spawned task
//! that waits, never more than [`parallelism`] minus the caller, counted
//! process-wide so nested or concurrent scopes never oversubscribe the
//! machine) and end with the scope. Nothing outlives the call: zero threads
//! and zero work at rest.
//!
//! Inside a scope every participant (the caller and each helper) owns a
//! deque: the owner pops its newest task (LIFO, warm cache), the others
//! steal the oldest one (FIFO). A participant that finds nothing parks on a
//! `Condvar` after one bounded pass over the deques; no spinning.
//!
//! The calling thread always participates: it runs tasks while it waits, so
//! a scope finishes even when no helper can be started (one hardware thread,
//! the budget already lent to an outer scope, `wasm32`, a
//! [`limit_threads`] guard). Then every task runs on the caller, in spawn
//! order, with the same results.
//!
//! # Panics
//!
//! A panicking task is caught (`catch_unwind`): the other tasks still run,
//! the scope still joins, and the call returns [`TaskPanicked`] with the
//! first panic's message. Nothing is re-raised.
//!
//! # Not on the UI thread
//!
//! A scope blocks its caller until every task ended. Called from the main
//! conductor (inside [`MainConductor::drain`](crate::conductor::MainConductor::drain))
//! it blocks the UI for the whole computation: [`stats`] counts it in
//! [`ParallelStats::main_thread_calls`] and debug builds print one warning.
//! Prefer calling it inside a [`Traits::compute`](crate::conductor::Traits::compute)
//! job and posting the result back.
use crate::conductor::lock;
use crate::conductor::steal;
use std::any::Any;
use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering as Atomic};
use std::sync::{Condvar, Mutex};

/// Test-only switch: the previous scan (victim `me + 1` first, one job).
#[cfg(test)]
pub(crate) static LEGACY_STEAL: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Name of every helper thread a scope lends itself.
pub const HELPER_THREAD_NAME: &str = "iron-fork";

/// Below this many elements per merge, [`par_sort_by`] merges on one thread.
const MERGE_GRAIN: usize = 8_192;

/// A task of a scope (or the scope body) panicked. The other tasks ran and
/// the scope joined before this was returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskPanicked {
    message: String,
}

impl TaskPanicked {
    fn from_payload(payload: &(dyn Any + Send)) -> Self {
        let message = crate::common::panic_text(payload)
            .unwrap_or("a parallel task panicked")
            .to_owned();
        Self { message }
    }
    /// The panic message of the first task that panicked.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for TaskPanicked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "parallel task panicked: {}", self.message)
    }
}
impl std::error::Error for TaskPanicked {}

/// Counters of the fork-join layer since the process started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ParallelStats {
    /// Scopes entered (each [`join`] and slice helper that went parallel is one).
    pub scopes: u64,
    /// Tasks spawned into scopes.
    pub tasks: u64,
    /// Tasks run by a participant other than the one whose deque held them.
    pub steals: u64,
    /// Helper threads started.
    pub helpers_started: u64,
    /// Tasks (or scope bodies) that panicked.
    pub panics: u64,
    /// Scopes entered on the main conductor's thread while it drained (they
    /// block the UI).
    pub main_thread_calls: u64,
}

static SCOPES: AtomicU64 = AtomicU64::new(0);
static TASKS: AtomicU64 = AtomicU64::new(0);
static STEALS: AtomicU64 = AtomicU64::new(0);
static HELPERS_STARTED: AtomicU64 = AtomicU64::new(0);
static PANICS: AtomicU64 = AtomicU64::new(0);
static MAIN_CALLS: AtomicU64 = AtomicU64::new(0);
/// Helper threads alive now, process-wide.
static HELPERS_LIVE: AtomicUsize = AtomicUsize::new(0);

/// Counters of the fork-join layer (cheap: a few atomic loads).
pub fn stats() -> ParallelStats {
    ParallelStats {
        scopes: SCOPES.load(Atomic::Relaxed),
        tasks: TASKS.load(Atomic::Relaxed),
        steals: STEALS.load(Atomic::Relaxed),
        helpers_started: HELPERS_STARTED.load(Atomic::Relaxed),
        panics: PANICS.load(Atomic::Relaxed),
        main_thread_calls: MAIN_CALLS.load(Atomic::Relaxed),
    }
}

/// Helper threads alive now (0 at rest: helpers end with their scope).
pub fn live_helpers() -> usize {
    HELPERS_LIVE.load(Atomic::SeqCst)
}

/// Threads that may work on one computation at once: the hardware threads
/// (at least one). A scope uses the caller plus up to `parallelism() - 1`
/// helpers, fewer when other scopes already hold some. Always 1 on
/// `wasm32`.
pub fn parallelism() -> usize {
    if cfg!(target_arch = "wasm32") {
        return 1;
    }
    // Read once. On Linux and Android `available_parallelism` reads the
    // cgroup quota files on every call, and every compute scope asks: on
    // Android each read is an SELinux denial in the log (about 860 in 20 min
    // of an app run), besides the system calls.
    static HARDWARE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *HARDWARE
        .get_or_init(|| std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get))
}

iron_thread_store::thread_store! {
    /// Most participants of scopes started on this thread (`usize::MAX`: no limit).
    static THREAD_LIMIT: Cell<usize> = const { Cell::new(usize::MAX) };
    /// Depth of main-conductor drains running on this thread.
    static MAIN_DRAIN: Cell<u32> = const { Cell::new(0) };
}

/// Restores the previous thread limit when dropped (see [`limit_threads`]).
#[derive(Debug)]
#[must_use = "the limit ends when the guard is dropped"]
pub struct ThreadLimit {
    previous: usize,
}

impl Drop for ThreadLimit {
    fn drop(&mut self) {
        THREAD_LIMIT.with(|limit| limit.set(self.previous));
    }
}

/// Caps scopes started on this thread to `threads` participants (the
/// caller included) until the guard drops. `limit_threads(1)` runs every
/// task on the caller, in spawn order: deterministic, used by
/// [`TestRuntime::sequential_compute`](crate::conductor::TestRuntime::sequential_compute)
/// and by benchmarks that compare 1, 2, 4 and N threads. `0` counts as 1.
pub fn limit_threads(threads: usize) -> ThreadLimit {
    let previous = THREAD_LIMIT.with(|limit| limit.replace(threads.max(1)));
    ThreadLimit { previous }
}

/// Marks a main-conductor drain on this thread (see `MainConductor::drain`).
#[derive(Debug)]
pub(crate) struct MainDrainMark;

impl MainDrainMark {
    pub(crate) fn enter() -> Self {
        MAIN_DRAIN.with(|depth| depth.set(depth.get().saturating_add(1)));
        Self
    }
}

impl Drop for MainDrainMark {
    fn drop(&mut self) {
        MAIN_DRAIN.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

/// True while a main conductor drains on this thread.
pub fn on_main_conductor() -> bool {
    MAIN_DRAIN.with(Cell::get) > 0
}

fn note_entry() {
    SCOPES.fetch_add(1, Atomic::Relaxed);
    if on_main_conductor() {
        let first = MAIN_CALLS.fetch_add(1, Atomic::Relaxed) == 0;
        #[cfg(debug_assertions)]
        if first {
            eprintln!(
                "iron-conductor: compute::scope called on the main conductor's thread; \
                 it blocks the UI until every task ends (run it in a Traits::compute job)"
            );
        }
        let _ = first;
    }
}

/// Most helpers a new scope on this thread may start.
fn helper_cap() -> usize {
    let limit = THREAD_LIMIT.with(Cell::get);
    parallelism().min(limit).saturating_sub(1)
}

/// Takes one helper slot from the process-wide budget.
fn reserve_helper() -> bool {
    let max = parallelism().saturating_sub(1);
    let mut live = HELPERS_LIVE.load(Atomic::SeqCst);
    while live < max {
        match HELPERS_LIVE.compare_exchange_weak(live, live + 1, Atomic::SeqCst, Atomic::SeqCst) {
            Ok(_) => return true,
            Err(now) => live = now,
        }
    }
    false
}

/// Gives a helper slot back when the helper ends (or never started).
struct HelperSlot;
impl Drop for HelperSlot {
    fn drop(&mut self) {
        HELPERS_LIVE.fetch_sub(1, Atomic::SeqCst);
    }
}

type Job<'env> = Box<dyn FnOnce() + Send + 'env>;

/// State shared by the participants of one scope.
struct Shared<'env> {
    /// One deque per participant; index 0 is the caller.
    deques: Vec<Mutex<VecDeque<Job<'env>>>>,
    /// Participants started so far (the caller included).
    live: AtomicUsize,
    /// Round-robin cursor of `push`.
    next: AtomicUsize,
    /// Tasks in the deques.
    queued: AtomicUsize,
    /// Tasks spawned and not finished.
    pending: AtomicUsize,
    /// The scope body returned: helpers leave once `pending` is 0.
    closing: std::sync::atomic::AtomicBool,
    sleep: Mutex<()>,
    wake: Condvar,
    panic: Mutex<Option<TaskPanicked>>,
}

impl std::fmt::Debug for Shared<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("participants", &self.deques.len())
            .field("pending", &self.pending.load(Atomic::Relaxed))
            .finish_non_exhaustive()
    }
}

impl<'env> Shared<'env> {
    fn new(participants: usize) -> Self {
        Self {
            deques: (0..participants.max(1))
                .map(|_| Mutex::new(VecDeque::new()))
                .collect(),
            live: AtomicUsize::new(1),
            next: AtomicUsize::new(0),
            queued: AtomicUsize::new(0),
            pending: AtomicUsize::new(0),
            closing: std::sync::atomic::AtomicBool::new(false),
            sleep: Mutex::new(()),
            wake: Condvar::new(),
            panic: Mutex::new(None),
        }
    }

    fn notify(&self, all: bool) {
        // Taking the lock orders this wake after a participant's check.
        drop(lock(&self.sleep));
        if all {
            self.wake.notify_all();
        } else {
            self.wake.notify_one();
        }
    }

    fn push(&self, job: Job<'env>) {
        self.pending.fetch_add(1, Atomic::SeqCst);
        self.queued.fetch_add(1, Atomic::SeqCst);
        let live = self.live.load(Atomic::SeqCst).max(1);
        let slot = self.next.fetch_add(1, Atomic::Relaxed) % live;
        match self.deques.get(slot).or_else(|| self.deques.first()) {
            Some(deque) => lock(deque).push_back(job),
            None => {
                // No deque at all cannot happen (`new` makes one); run it.
                self.queued.fetch_sub(1, Atomic::SeqCst);
                self.run(job);
                return;
            }
        }
        self.notify(false);
    }

    /// Own deque first (newest task, or oldest when `fifo`), then one pass
    /// stealing the oldest task of every other deque.
    fn find(&self, me: usize, fifo: bool) -> Option<Job<'env>> {
        if self.queued.load(Atomic::SeqCst) == 0 {
            return None;
        }
        if let Some(own) = self.deques.get(me) {
            let mut own = lock(own);
            let job = if fifo {
                own.pop_front()
            } else {
                own.pop_back()
            };
            if let Some(job) = job {
                self.queued.fetch_sub(1, Atomic::SeqCst);
                return Some(job);
            }
        }
        let count = self.deques.len();
        #[cfg(test)]
        let legacy = LEGACY_STEAL.load(Atomic::Relaxed);
        #[cfg(not(test))]
        let legacy = false;
        let start = if legacy {
            1
        } else {
            steal::start_offset(me, count)
        };
        for n in 0..count.saturating_sub(1) {
            let victim = steal::victim_at(me, count, start, n);
            let mut extras = Vec::new();
            let job = self.deques.get(victim).and_then(|d| {
                let mut d = lock(d);
                if legacy {
                    d.pop_front()
                } else {
                    steal::steal_half(&mut d, &mut extras)
                }
            });
            if let Some(job) = job {
                self.queued.fetch_sub(1, Atomic::SeqCst);
                STEALS.fetch_add(1, Atomic::Relaxed);
                if !extras.is_empty() {
                    if let Some(own) = self.deques.get(me) {
                        lock(own).extend(extras);
                        // The moved jobs are stealable by others now.
                        self.notify(false);
                    }
                }
                return Some(job);
            }
        }
        None
    }

    fn run(&self, job: Job<'env>) {
        if let Err(payload) = catch_unwind(AssertUnwindSafe(job)) {
            self.record_panic(payload.as_ref());
        }
        if self.pending.fetch_sub(1, Atomic::SeqCst) == 1 {
            self.notify(true);
        }
    }

    fn record_panic(&self, payload: &(dyn Any + Send)) {
        PANICS.fetch_add(1, Atomic::Relaxed);
        let mut first = lock(&self.panic);
        if first.is_none() {
            *first = Some(TaskPanicked::from_payload(payload));
        }
    }

    /// Runs tasks until the scope is over. The caller (`me == 0`) leaves
    /// when no task is pending; a helper leaves when, in addition, the body
    /// returned.
    fn participate(&self, me: usize, fifo: bool) {
        loop {
            if let Some(job) = self.find(me, fifo) {
                self.run(job);
                continue;
            }
            let guard = lock(&self.sleep);
            if self.queued.load(Atomic::SeqCst) > 0 {
                continue;
            }
            let pending = self.pending.load(Atomic::SeqCst);
            let done = pending == 0 && (me == 0 || self.closing.load(Atomic::SeqCst));
            if done {
                return;
            }
            // Parked until a task arrives or the last one ends.
            drop(
                self.wake
                    .wait(guard)
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
        }
    }
}

/// A fork-join scope: tasks spawned on it may borrow anything that outlives
/// the [`scope`] call (`'env`), and all of them have ended when `scope`
/// returns. Created by [`scope`]; tasks themselves fork further with a
/// nested [`scope`] or [`join`].
pub struct Scope<'a, 'env> {
    shared: &'a Shared<'env>,
    start_helper: &'a dyn Fn() -> bool,
    cap: usize,
    started: Cell<usize>,
}

impl std::fmt::Debug for Scope<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scope")
            .field("helpers", &self.started.get())
            .field("cap", &self.cap)
            .finish_non_exhaustive()
    }
}

impl<'env> Scope<'_, 'env> {
    /// Queues `task`. It runs on a helper or on the caller, at the latest
    /// while the caller waits at the end of [`scope`]. Starts one more
    /// helper when the waiting tasks outnumber the helpers and the budget
    /// allows.
    pub fn spawn(&self, task: impl FnOnce() + Send + 'env) {
        TASKS.fetch_add(1, Atomic::Relaxed);
        self.shared.push(Box::new(task));
        let started = self.started.get();
        if started < self.cap
            && started < self.shared.queued.load(Atomic::SeqCst)
            && (self.start_helper)()
        {
            self.started.set(started + 1);
        }
    }
    /// Participants so far: the caller plus the helpers started.
    pub fn participants(&self) -> usize {
        self.started.get() + 1
    }
}

/// Starts helper `slot` on `threads`. False when the budget is spent or the
/// system refused the thread.
fn start_helper<'scope, 'env>(
    threads: &'scope std::thread::Scope<'scope, '_>,
    shared: &'scope Shared<'env>,
    slot: usize,
) -> bool
where
    'env: 'scope,
{
    if !reserve_helper() {
        return false;
    }
    let held = HelperSlot;
    shared.live.fetch_max(slot + 1, Atomic::SeqCst);
    let spawned = std::thread::Builder::new()
        .name(HELPER_THREAD_NAME.to_owned())
        .spawn_scoped(threads, move || {
            let _held = held;
            shared.participate(slot, false);
        });
    match spawned {
        Ok(_) => {
            HELPERS_STARTED.fetch_add(1, Atomic::Relaxed);
            true
        }
        // The closure (and its `HelperSlot`) was dropped: the slot is back.
        Err(_) => false,
    }
}

/// Runs `body` with a [`Scope`] and returns once `body` and every task it
/// spawned have ended. The caller runs tasks while it waits.
///
/// ```
/// use iron_engine_runtime::conductor::compute;
///
/// let mut halves = [0u64; 2];
/// let data: Vec<u64> = (1..=1_000).collect();
/// let (left, right) = data.split_at(500);
/// let [a, b] = &mut halves;
/// compute::scope(|s| {
///     s.spawn(|| *a = left.iter().sum());
///     s.spawn(|| *b = right.iter().sum());
/// })?;
/// assert_eq!(halves[0] + halves[1], 500_500);
/// # Ok::<(), compute::TaskPanicked>(())
/// ```
///
/// Errors: [`TaskPanicked`] when `body` or a task panicked (after every
/// task ended).
pub fn scope<'env, F, R>(body: F) -> Result<R, TaskPanicked>
where
    F: for<'a> FnOnce(&Scope<'a, 'env>) -> R,
{
    note_entry();
    let cap = helper_cap();
    // With no helper possible, the caller runs the tasks in spawn order.
    let fifo = cap == 0;
    let shared: Shared<'env> = Shared::new(cap + 1);
    let output = std::thread::scope(|threads| {
        let next_slot = Cell::new(1usize);
        let start = || {
            let slot = next_slot.get();
            let started = start_helper(threads, &shared, slot);
            if started {
                next_slot.set(slot + 1);
            }
            started
        };
        let scope = Scope {
            shared: &shared,
            start_helper: &start,
            cap,
            started: Cell::new(0),
        };
        let output = catch_unwind(AssertUnwindSafe(|| body(&scope)));
        shared.participate(0, fifo);
        shared
            .closing
            .store(true, std::sync::atomic::Ordering::SeqCst);
        shared.notify(true);
        output
    });
    let task_panic = lock(&shared.panic).take();
    match (output, task_panic) {
        (Ok(value), None) => Ok(value),
        (Ok(_), Some(panic)) => Err(panic),
        (Err(payload), _) => {
            PANICS.fetch_add(1, Atomic::Relaxed);
            Err(TaskPanicked::from_payload(payload.as_ref()))
        }
    }
}

/// Runs `a` and `b`, possibly in parallel, and returns both results. `a`
/// runs on the caller; `b` on a helper, or on the caller after `a` when no
/// helper is free. Nested joins are fine (inner ones run inline once the
/// helper budget is spent).
///
/// Errors: [`TaskPanicked`] when `a` or `b` panicked (after both ended).
pub fn join<A, B, RA, RB>(a: A, b: B) -> Result<(RA, RB), TaskPanicked>
where
    A: FnOnce() -> RA + Send,
    B: FnOnce() -> RB + Send,
    RA: Send,
    RB: Send,
{
    let mut right = None;
    let slot = &mut right;
    let left = scope(|s| {
        s.spawn(move || *slot = Some(b()));
        a()
    })?;
    right
        .map(|right| (left, right))
        .ok_or_else(|| TaskPanicked {
            message: "join: the second task did not answer".to_owned(),
        })
}

/// Elements one task should cover in a slice of `len`: about four tasks per
/// possible participant, never less than `min` (so tiny inputs stay on few
/// tasks).
fn task_len(len: usize, min: usize) -> usize {
    let participants = helper_cap() + 1;
    let pieces = participants.saturating_mul(4).max(1);
    len.div_ceil(pieces).max(min).max(1)
}

/// True when the slice is too short (or the caller limited to one thread)
/// to be worth a scope.
fn sequential(len: usize, min_chunk: usize) -> bool {
    len <= min_chunk.max(1) || helper_cap() == 0
}

fn caught<R>(f: impl FnOnce() -> R) -> Result<R, TaskPanicked> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|payload| {
        PANICS.fetch_add(1, Atomic::Relaxed);
        TaskPanicked::from_payload(payload.as_ref())
    })
}

/// Calls `f(index, chunk)` for every chunk of `slice.chunks(chunk_size)`
/// and returns the results in chunk order. Consecutive chunks are grouped
/// into tasks run in parallel; the chunks (and so the results) are the same
/// whatever the number of threads. Pick `chunk_size` so a group of chunks
/// costs some tens of microseconds. `0` counts as 1.
///
/// Errors: [`TaskPanicked`] when a call panicked.
pub fn par_chunks<T, R, F>(slice: &[T], chunk_size: usize, f: F) -> Result<Vec<R>, TaskPanicked>
where
    T: Sync,
    R: Send,
    F: Fn(usize, &[T]) -> R + Sync,
{
    let chunk = chunk_size.max(1);
    if sequential(slice.len(), chunk) {
        return caught(|| {
            slice
                .chunks(chunk)
                .enumerate()
                .map(|(index, part)| f(index, part))
                .collect()
        });
    }
    let per_task = task_len(slice.len(), chunk).div_ceil(chunk);
    let block = per_task.saturating_mul(chunk);
    let mut parts: Vec<Vec<R>> = slice.chunks(block).map(|_| Vec::new()).collect();
    let f = &f;
    scope(|s| {
        for ((task, piece), out) in slice.chunks(block).enumerate().zip(parts.iter_mut()) {
            s.spawn(move || {
                let first = task.saturating_mul(per_task);
                out.extend(
                    piece
                        .chunks(chunk)
                        .enumerate()
                        .map(|(index, part)| f(first + index, part)),
                );
            });
        }
    })?;
    Ok(parts.into_iter().flatten().collect())
}

/// Calls `f(index, chunk)` on every chunk of `slice.chunks_mut(chunk_size)`
/// (for example the row bands of a raster), consecutive chunks grouped into
/// parallel tasks. `0` counts as 1.
///
/// Errors: [`TaskPanicked`] when a call panicked (the other tasks still
/// ran).
pub fn par_chunks_mut<T, F>(slice: &mut [T], chunk_size: usize, f: F) -> Result<(), TaskPanicked>
where
    T: Send,
    F: Fn(usize, &mut [T]) + Sync,
{
    let chunk = chunk_size.max(1);
    if sequential(slice.len(), chunk) {
        return caught(|| {
            for (index, part) in slice.chunks_mut(chunk).enumerate() {
                f(index, part);
            }
        });
    }
    let per_task = task_len(slice.len(), chunk).div_ceil(chunk);
    let block = per_task.saturating_mul(chunk);
    let f = &f;
    scope(|s| {
        for (task, piece) in slice.chunks_mut(block).enumerate() {
            s.spawn(move || {
                let first = task.saturating_mul(per_task);
                for (index, part) in piece.chunks_mut(chunk).enumerate() {
                    f(first + index, part);
                }
            });
        }
    })
}

/// `slice.iter().map(f).collect()`, in parallel by tasks of at least
/// `min_chunk` elements. Same order as the sequential version.
///
/// Errors: [`TaskPanicked`] when `f` panicked.
pub fn par_map<T, U, F>(slice: &[T], min_chunk: usize, f: F) -> Result<Vec<U>, TaskPanicked>
where
    T: Sync,
    U: Send,
    F: Fn(&T) -> U + Sync,
{
    let block = task_len(slice.len(), min_chunk.max(1));
    let parts = par_chunks(slice, block, |_, chunk| {
        chunk.iter().map(&f).collect::<Vec<U>>()
    })?;
    let mut out = Vec::with_capacity(slice.len());
    for part in parts {
        out.extend(part);
    }
    Ok(out)
}

/// Calls `f` on every element, in parallel by tasks of at least `min_chunk`
/// elements (no order between tasks).
///
/// Errors: [`TaskPanicked`] when `f` panicked.
pub fn par_for_each<T, F>(slice: &[T], min_chunk: usize, f: F) -> Result<(), TaskPanicked>
where
    T: Sync,
    F: Fn(&T) + Sync,
{
    let block = task_len(slice.len(), min_chunk.max(1));
    par_chunks(slice, block, |_, chunk| chunk.iter().for_each(&f)).map(drop)
}

/// Stable sort by `compare`, in parallel (merge sort):
///
/// 1. one run per participant (at least `min_chunk` elements) is sorted in
///    place with `slice::sort_by`, in parallel;
/// 2. the runs are merged pairwise between the slice and one buffer of
///    `len` clones (ping-pong), every merge cut into independent pieces by
///    binary search (co-rank), so even the last merge uses every
///    participant;
/// 3. if the result ends in the buffer it is cloned back, in parallel.
///
/// Equal elements keep their order, exactly like `slice::sort_by`, so the
/// result is identical to the sequential sort for any number of threads.
///
/// `T: Clone` is the price of no `unsafe`: moving elements into a buffer
/// and back without cloning needs raw copies. Cheap-to-clone elements (row
/// indices, numbers, small keys) are the intended use; sort indices instead
/// of large values. Below `min_chunk` elements, or limited to one thread,
/// it is exactly `slice.sort_by(compare)` (no clone).
///
/// Errors: [`TaskPanicked`] when `compare` panicked; the slice then holds
/// a permutation of possibly cloned elements in an unspecified order.
pub fn par_sort_by<T, F>(slice: &mut [T], min_chunk: usize, compare: F) -> Result<(), TaskPanicked>
where
    T: Send + Sync + Clone,
    F: Fn(&T, &T) -> Ordering + Sync,
{
    let len = slice.len();
    if sequential(len, min_chunk) {
        return caught(|| slice.sort_by(&compare));
    }
    let participants = helper_cap() + 1;
    let run = len.div_ceil(participants).max(min_chunk.max(1));
    let compare = &compare;
    let Some(filler) = slice.first().cloned() else {
        return Ok(());
    };
    // The merge buffer (every slot is overwritten by the first merge) is
    // allocated and touched by one participant while the others sort runs:
    // the page faults of a large buffer cost as much as a merge level.
    let mut buffer: Vec<T> = Vec::new();
    {
        let target = &mut buffer;
        scope(|s| {
            s.spawn(move || *target = vec![filler; len]);
            for chunk in slice.chunks_mut(run) {
                s.spawn(move || chunk.sort_by(compare));
            }
        })?;
    }
    if run >= len {
        return Ok(());
    }
    let piece = task_len(len, MERGE_GRAIN);
    let mut in_slice = true;
    let mut width = run;
    while width < len {
        if in_slice {
            merge_level(slice, &mut buffer, width, piece, compare)?;
        } else {
            merge_level(&buffer, slice, width, piece, compare)?;
        }
        in_slice = !in_slice;
        width = width.saturating_mul(2);
    }
    if !in_slice {
        let source = &buffer;
        par_chunks_mut(slice, piece, |index, chunk| {
            let start = index.saturating_mul(piece);
            if let Some(from) = source.get(start..start + chunk.len()) {
                chunk.clone_from_slice(from);
            }
        })?;
    }
    Ok(())
}

/// Merges every pair of adjacent sorted runs of `width` elements of `src`
/// into `dst`, in pieces of about `piece` output elements.
fn merge_level<T, F>(
    src: &[T],
    dst: &mut [T],
    width: usize,
    piece: usize,
    compare: &F,
) -> Result<(), TaskPanicked>
where
    T: Send + Sync + Clone,
    F: Fn(&T, &T) -> Ordering + Sync,
{
    let pair = width.saturating_mul(2);
    scope(|s| {
        for (block, out_block) in src.chunks(pair).zip(dst.chunks_mut(pair)) {
            let (left, right) = block.split_at(width.min(block.len()));
            let mut start = 0;
            for out in out_block.chunks_mut(piece.max(1)) {
                let end = start + out.len();
                let (i0, j0) = co_rank(compare, left, right, start);
                let (i1, j1) = co_rank(compare, left, right, end);
                let l = left.get(i0..i1).unwrap_or_default();
                let r = right.get(j0..j1).unwrap_or_default();
                s.spawn(move || merge_into(compare, l, r, out));
                start = end;
            }
        }
    })
}

/// How many of the first `k` merged elements come from `left` and how many
/// from `right` (stable: on ties `left` goes first).
fn co_rank<T, F: Fn(&T, &T) -> Ordering>(
    compare: &F,
    left: &[T],
    right: &[T],
    k: usize,
) -> (usize, usize) {
    let mut lo = k.saturating_sub(right.len());
    let mut hi = k.min(left.len());
    // Smallest `i` that is not too small: `left[i]` must not tie or beat
    // `right[k - i - 1]` (it would have been taken before it).
    while lo < hi {
        let i = lo + (hi - lo) / 2;
        let j = k - i;
        let too_small = match (left.get(i), j.checked_sub(1).and_then(|p| right.get(p))) {
            (Some(l), Some(r)) => compare(r, l) != Ordering::Less,
            _ => false,
        };
        if too_small {
            lo = i + 1;
        } else {
            hi = i;
        }
    }
    (lo, k - lo)
}

/// Stable merge of two sorted runs into `out` (`out.len()` elements).
fn merge_into<T: Clone, F: Fn(&T, &T) -> Ordering>(
    compare: &F,
    left: &[T],
    right: &[T],
    out: &mut [T],
) {
    let mut left = left.iter().peekable();
    let mut right = right.iter().peekable();
    for slot in out.iter_mut() {
        let take_right = match (left.peek(), right.peek()) {
            (Some(l), Some(r)) => compare(r, l) == Ordering::Less,
            (None, Some(_)) => true,
            _ => false,
        };
        let next = if take_right {
            right.next()
        } else {
            left.next()
        };
        if let Some(value) = next {
            slot.clone_from(value);
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_types)] // wall-clock timing of a benchmark-style test
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    fn work(rounds: u64, seed: u64) -> u64 {
        let mut x = seed | 1;
        for _ in 0..rounds {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
        }
        x
    }

    fn cost(i: usize, len: usize, skewed: bool) -> u64 {
        if skewed && i < len / 20 {
            50 * 400
        } else {
            400
        }
    }

    /// Median of five runs, in milliseconds.
    fn time(items: &[usize], skewed: bool, legacy: bool) -> f64 {
        LEGACY_STEAL.store(legacy, Atomic::Relaxed);
        let len = items.len();
        let mut runs: Vec<f64> = (0..5)
            .map(|_| {
                let t = Instant::now();
                let out = par_map(items, 64, |&i| work(cost(i, len, skewed), i as u64));
                std::hint::black_box(&out);
                t.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        LEGACY_STEAL.store(false, Atomic::Relaxed);
        runs.sort_by(f64::total_cmp);
        runs.get(2).copied().unwrap_or(0.0)
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "wasm32 cannot block and has no std clock"
    )]
    fn skewed_par_map_matches_sequential_and_reports_timing() {
        static BUSY: AtomicBool = AtomicBool::new(false);
        while BUSY.swap(true, Atomic::SeqCst) {
            std::thread::yield_now();
        }
        // Interpreted, the whole list takes hours.
        let items: Vec<usize> = (0..if cfg!(miri) { 300 } else { 20_000 }).collect();
        for skewed in [true, false] {
            let len = items.len();
            let expected: Vec<u64> = items
                .iter()
                .map(|&i| work(cost(i, len, skewed), i as u64))
                .collect();
            let got = par_map(&items, 64, |&i| work(cost(i, len, skewed), i as u64));
            assert_eq!(got.as_deref().ok(), Some(expected.as_slice()));
            let before = time(&items, skewed, true);
            let after = time(&items, skewed, false);
            let label = if skewed { "skewed" } else { "uniform" };
            println!(
                "par_map {label}: before (me+1, steal one) {before:.2} ms, \
                 after (random victim, steal half) {after:.2} ms"
            );
        }
        BUSY.store(false, Atomic::SeqCst);
    }
}
