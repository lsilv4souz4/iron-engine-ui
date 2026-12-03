//! Watch of the lone deque jobs.
//!
//! A job a worker submits to its own pool goes to that worker's deque. When
//! it is the only job there, its own worker normally takes it as soon as the
//! job that submitted it ends (a chain of jobs). Waking another worker for
//! it costs a wake-up and moves the chain to another thread, so the push
//! wakes nobody and tells the watch instead.
//!
//! Only the compute pool has a watch: its jobs do not block, and a late
//! start there costs throughput, not a deadline. The I/O pools keep waking
//! a worker at every push.
//!
//! The watch is one thread, started by the first such push. It bounds how
//! long a lone job can wait behind a busy owner: it looks as soon as it is
//! woken and then every [`WATCH_TICK`]; a look that finds a job in the
//! deques wakes a worker, exactly as the push would have.
//!
//! Only a chain is handed to the watch: the first push of a job that itself
//! came from a deque. A job that came from the shared queue, and a job that
//! pushes again, may be spreading work: their pushes wake a worker
//! themselves, as before. After [`QUIET_LOOKS`] looks with
//! nothing queued and nothing pushed it parks without a timeout: at rest it
//! costs nothing.
use super::*;
use std::sync::atomic::AtomicU8;
use std::sync::Weak;
use std::thread::Thread;

/// Name of the watch thread of a pool.
pub const WATCH_THREAD_NAME: &str = "iron-pool-watch";

/// Time between two looks of the watch while deque jobs are being pushed.
pub const WATCH_TICK: Duration = Duration::from_micros(500);

/// Looks with nothing queued and nothing pushed before the watch parks.
const QUIET_LOOKS: u32 = 2;

const PARKED: u8 = 0;
const WATCHING: u8 = 1;

pub(super) static LONE_WATCH: AtomicBool = AtomicBool::new(true);

/// Turns the watch of lone deque jobs on or off (on by default). Off, every
/// deque push wakes a worker. For benchmarks.
#[doc(hidden)]
pub fn set_lone_watch(enabled: bool) {
    LONE_WATCH.store(enabled, Ordering::SeqCst);
}

pub(super) struct Watch {
    state: AtomicU8,
    thread: Mutex<Option<Thread>>,
    /// Workers the watch woke for a job nobody took (statistics).
    pub(super) rescues: AtomicU64,
}

impl Watch {
    pub(super) fn new() -> Self {
        Self {
            state: AtomicU8::new(PARKED),
            thread: Mutex::new(None),
            rescues: AtomicU64::new(0),
        }
    }

    /// Hands a lone job to the watch. False when there is no watch (it is
    /// off, or its thread could not start): the caller wakes a worker.
    ///
    /// Called after the job is counted in `local_len`: the watch stores
    /// `PARKED` before its last check of `local_len`, so it either sees the
    /// job or is unparked here.
    pub(super) fn arm(&self, pool: &Arc<Pool>) -> bool {
        if pool.config.kind != TaskKind::Compute || !LONE_WATCH.load(Ordering::Relaxed) {
            return false;
        }
        if self.state.load(Ordering::SeqCst) == WATCHING {
            return true;
        }
        let mut thread = lock(&self.thread);
        if thread.is_none() {
            let weak = Arc::downgrade(pool);
            let Ok(handle) = std::thread::Builder::new()
                .name(WATCH_THREAD_NAME.to_owned())
                .spawn(move || watch(&weak))
            else {
                return false;
            };
            *thread = Some(handle.thread().clone());
        }
        if let Some(thread) = thread.as_ref() {
            thread.unpark();
        }
        true
    }

    /// True while the watch thread is parked (or was never started).
    #[cfg(test)]
    pub(super) fn is_parked(&self) -> bool {
        self.state.load(Ordering::SeqCst) == PARKED
    }

    /// True once the watch thread was started.
    #[cfg(test)]
    pub(super) fn is_started(&self) -> bool {
        lock(&self.thread).is_some()
    }

    /// Lets the watch thread of a dropped pool end.
    pub(super) fn release(&self) {
        if let Some(thread) = lock(&self.thread).as_ref() {
            thread.unpark();
        }
    }
}

/// One look: wakes a worker when a job waits in the deques. Returns the
/// push count and whether all was quiet (nothing waiting, nothing pushed
/// since `last`).
///
/// A chain that is between its push and its take at this very instant gets
/// a spare wake-up, once per look at most: what every push cost before.
fn look(pool: &Arc<Pool>, last: u64) -> (u64, bool) {
    let waiting = pool.local_len.load(Ordering::SeqCst) > 0;
    let pushes = pool.local_pushes.load(Ordering::Relaxed);
    if waiting {
        pool.watch.rescues.fetch_add(1, Ordering::Relaxed);
        pool.wake_for_local();
    }
    (pushes, !waiting && pushes == last)
}

fn watch(pool: &Weak<Pool>) {
    loop {
        // Parked while the deques are empty. The pool is not kept alive
        // across the park.
        {
            let Some(pool) = pool.upgrade() else { return };
            pool.watch.state.store(PARKED, Ordering::SeqCst);
            if pool.local_len.load(Ordering::SeqCst) == 0 {
                drop(pool);
                std::thread::park();
            }
        }
        let Some(first) = pool.upgrade() else { return };
        first.watch.state.store(WATCHING, Ordering::SeqCst);
        let mut last = first.local_pushes.load(Ordering::Relaxed);
        drop(first);
        // The first look comes right away: waking this thread already took
        // far longer than a worker needs to take its own lone job.
        let mut quiet = 0;
        while quiet < QUIET_LOOKS {
            let Some(pool) = pool.upgrade() else { return };
            let (pushes, was_quiet) = look(&pool, last);
            drop(pool);
            last = pushes;
            quiet = if was_quiet { quiet + 1 } else { 0 };
            if quiet < QUIET_LOOKS {
                std::thread::sleep(WATCH_TICK);
            }
        }
    }
}
