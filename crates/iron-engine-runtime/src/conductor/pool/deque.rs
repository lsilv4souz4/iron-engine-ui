//! Work stealing: per-worker deques, stealing and the global switch.
use super::*;

/// Whether fan-out submissions from a worker use its deque (default on).
pub(super) static WORK_STEALING: AtomicBool = AtomicBool::new(true);

/// Turns the per-worker deques on or off for the whole process (the jobs
/// already in deques still run). For benchmarks that compare the shared
/// queue alone with work stealing; applications leave it on.
#[doc(hidden)]
pub fn set_work_stealing(enabled: bool) {
    WORK_STEALING.store(enabled, Ordering::SeqCst);
}

#[cfg(not(target_arch = "wasm32"))]
iron_thread_store::thread_store! {
    /// The pool (by address) and deque slot of the worker running on this thread.
    pub(super) static WORKER: std::cell::Cell<Option<(usize, usize)>> = const { std::cell::Cell::new(None) };
    /// True while this worker runs a job that came from a deque (its own
    /// or a stolen one), false for a job of the shared queue.
    pub(super) static DEQUE_JOB: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// True once the job running on this worker pushed to its deque.
    pub(super) static PUSHED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Pool {
    pub(super) fn stealing_stats(&self) -> WorkStealingStats {
        WorkStealingStats {
            local_pushes: self.local_pushes.load(Ordering::Relaxed),
            steals: self.steals.load(Ordering::Relaxed),
            local_panicked: self.local_panicked.load(Ordering::Relaxed),
            local_queued: self.local_len.load(Ordering::SeqCst),
        }
    }

    /// The deque slot of the current thread when it is a worker of this pool.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn own_slot(&self) -> Option<usize> {
        let id = self.id();
        WORKER
            .with(std::cell::Cell::get)
            .and_then(|(pool, slot)| (pool == id).then_some(slot))
    }

    /// Fan-out fast path: pushes `task` to the calling worker's deque
    /// without the pool lock. Gives the task back when it does not qualify
    /// or the pool is at capacity (the shared path then refuses it with the
    /// usual accounting).
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn push_local(self: &Arc<Self>, task: Task) -> Result<(), Task> {
        if task.priority != TaskPriority::UserVisible
            || task.sequence.is_some()
            || !WORK_STEALING.load(Ordering::Relaxed)
        {
            return Err(task);
        }
        let Some(deque) = self.own_slot().and_then(|slot| self.locals.get(slot)) else {
            return Err(task);
        };
        let before = self.local_len.fetch_add(1, Ordering::SeqCst);
        if before + self.queued_hint.load(Ordering::SeqCst) >= self.config.capacity {
            self.local_len.fetch_sub(1, Ordering::SeqCst);
            return Err(task);
        }
        let lone = {
            let mut deque = lock(deque);
            deque.push_back(task);
            deque.len() == 1
        };
        self.local_pushes.fetch_add(1, Ordering::Relaxed);
        // The only job of this deque: this worker takes it itself when its
        // current job ends, and the watch covers the case where it does not.
        // Only inside a chain: the running job came from a deque (it is a
        // continuation itself) and this is its first push. Any other job
        // that pushes may be spreading work, and wakes a worker as before.
        let first = !PUSHED.with(|pushed| pushed.replace(true));
        if lone && first && DEQUE_JOB.with(std::cell::Cell::get) && self.watch.arm(self) {
            return Ok(());
        }
        self.wake_for_local();
        Ok(())
    }

    /// Wakes (or starts) a worker for jobs waiting in the deques.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn wake_for_local(self: &Arc<Self>) {
        // No pool lock: a parking worker announces itself before its last
        // check of `local_len`, so it either sees this job or is woken.
        if !self.sleepers.notify() && self.threads_hint.load(Ordering::SeqCst) < self.config.threads
        {
            let mut st = lock(&self.state);
            if st.threads < self.config.threads && st.idle == 0 {
                let _ = self.start_worker(&mut st);
            }
        }
    }

    /// Own deque first (newest job), then one pass stealing the oldest job
    /// of every other deque.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn find_local(&self, slot: usize, steal: bool) -> Option<Task> {
        if self.local_len.load(Ordering::SeqCst) == 0 {
            return None;
        }
        let own = self.locals.get(slot).and_then(|d| lock(d).pop_back());
        if let Some(task) = own {
            self.local_len.fetch_sub(1, Ordering::SeqCst);
            return Some(task);
        }
        if !steal {
            return None;
        }
        let count = self.locals.len();
        let start = crate::conductor::steal::start_offset(slot, count);
        for n in 0..count.saturating_sub(1) {
            let victim = crate::conductor::steal::victim_at(slot, count, start, n);
            let mut extras = Vec::new();
            let stolen = self
                .locals
                .get(victim)
                .and_then(|d| crate::conductor::steal::steal_half(&mut lock(d), &mut extras));
            if let Some(task) = stolen {
                self.local_len.fetch_sub(1, Ordering::SeqCst);
                self.steals.fetch_add(1, Ordering::Relaxed);
                if !extras.is_empty() {
                    if let Some(own) = self.locals.get(slot) {
                        lock(own).extend(extras);
                        // Moved jobs are stealable again: wake a sleeper.
                        let _ = self.sleepers.notify();
                    }
                }
                return Some(task);
            }
        }
        None
    }

    /// Runs a job taken from a deque (never sequenced), counting it with
    /// atomics instead of the pool lock.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn run_local(&self, task: Task) {
        DEQUE_JOB.with(|flag| flag.set(true));
        self.local_running.fetch_add(1, Ordering::SeqCst);
        // Only the observer reads the wait of a deque job.
        let waited = if crate::observe::global().is_enabled() {
            waited_since(&self.clock, task.enqueued)
        } else {
            Duration::ZERO
        };
        let slot = WORKER.with(|w| w.get()).map_or(0, |(_, slot)| slot);
        let outcome = run_observed(self, slot, waited, task.run);
        self.local_running.fetch_sub(1, Ordering::SeqCst);
        let counter = match outcome {
            Outcome::Completed => &self.local_completed,
            Outcome::Panicked => &self.local_panicked,
            Outcome::Cancelled => &self.local_cancelled,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }
}
