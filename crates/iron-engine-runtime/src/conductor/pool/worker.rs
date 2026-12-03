//! Worker threads: exit (WorkerExit) and the loop of each worker.
use super::*;

/// Decrements the thread count when a worker ends; a worker that dies while
/// jobs wait is replaced at once (the next submission would also start one).
/// The jobs left in its deque move to the shared queue and its slot is
/// freed.
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct WorkerExit(Arc<Pool>, usize);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for WorkerExit {
    fn drop(&mut self) {
        let pool = &self.0;
        WORKER.with(|w| w.set(None));
        let mut st = lock(&pool.state);
        let left: Vec<Task> = pool
            .locals
            .get(self.1)
            .map(|d| lock(d).drain(..).collect())
            .unwrap_or_default();
        for mut task in left {
            // Its wait in the shared queue counts from here.
            task.enqueued.get_or_insert_with(|| pool.clock.now());
            pool.local_len.fetch_sub(1, Ordering::SeqCst);
            st.queued += 1;
            st.submitted += 1;
            pool.local_pushes.fetch_sub(1, Ordering::Relaxed);
            st.push_ready(task);
        }
        pool.queued_hint.store(st.queued, Ordering::SeqCst);
        st.free_slots.push(self.1);
        st.threads = st.threads.saturating_sub(1);
        pool.threads_hint.store(st.threads, Ordering::SeqCst);
        if !st.closed && st.ready() > st.idle && st.threads < pool.config.threads {
            let _ = pool.start_worker(&mut st);
        }
        drop(st);
        pool.sleepers.wake_all();
    }
}

/// What a worker does next.
#[cfg(not(target_arch = "wasm32"))]
pub(super) enum Next {
    /// A job of the shared queue.
    Shared(Task),
    /// Jobs wait in the deques: steal one.
    Steal,
    /// The pool closed (tests).
    Exit,
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn worker(pool: Arc<Pool>, slot: usize) {
    let _exit = WorkerExit(pool.clone(), slot);
    WORKER.with(|w| w.set(Some((pool.id(), slot))));
    pool.sleepers.register(slot);
    // Jobs taken from the own deque in a row; the shared queue gets a turn
    // after BACKGROUND_EVERY of them (its lanes keep their rules).
    let mut own_streak = 0u32;
    // Woken to look for work (see `Sleepers::searching`).
    let mut searching = false;
    loop {
        if own_streak < BACKGROUND_EVERY {
            if let Some(task) = pool.find_local(slot, false) {
                own_streak += 1;
                pool.run_local(task);
                continue;
            }
        }
        own_streak = 0;
        let next = {
            let mut st = lock(&pool.state);
            loop {
                if let Some(task) = st.pick() {
                    pool.queued_hint.store(st.queued, Ordering::SeqCst);
                    if std::mem::take(&mut searching) {
                        found_work(&pool, st.queued);
                    }
                    break Next::Shared(task);
                }
                if pool.local_len.load(Ordering::SeqCst) > 0 {
                    break Next::Steal;
                }
                if st.closed {
                    if std::mem::take(&mut searching) {
                        pool.sleepers.stop_searching();
                    }
                    break Next::Exit;
                }
                // Stops searching under the lock, before the announcement:
                // a submission either sees no searcher and wakes, or came
                // first and is seen by this worker.
                if std::mem::take(&mut searching) {
                    pool.sleepers.stop_searching();
                }
                st.idle += 1;
                pool.idle_hint.store(st.idle, Ordering::SeqCst);
                pool.sleepers.prepare(slot);
                // Re-checked after the announcement: a deque push either
                // sees it and wakes us, or happened before and is seen here.
                if pool.local_len.load(Ordering::SeqCst) > 0 && pool.sleepers.cancel(slot) {
                    st.idle -= 1;
                    pool.idle_hint.store(st.idle, Ordering::SeqCst);
                    break Next::Steal;
                }
                // Parked until a job arrives: no timeout, no spinning. The
                // lock is released first, so wakers never wait for it.
                drop(st);
                pool.sleepers.park(slot);
                searching |= pool.sleepers.woke_as_searcher(slot);
                st = lock(&pool.state);
                st.idle -= 1;
                pool.idle_hint.store(st.idle, Ordering::SeqCst);
            }
        };
        let task = match next {
            Next::Shared(task) => task,
            Next::Steal => {
                // One bounded pass; if another thief was faster, go round.
                if let Some(task) = pool.find_local(slot, true) {
                    if std::mem::take(&mut searching) {
                        found_work(&pool, pool.queued_hint.load(Ordering::SeqCst));
                    }
                    pool.run_local(task);
                } else {
                    std::thread::yield_now();
                }
                continue;
            }
            Next::Exit => return,
        };
        let waited = waited_since(&pool.clock, task.enqueued);
        #[cfg(test)]
        if task.die {
            lock(&pool.state).record(Outcome::Panicked, waited);
            std::panic::resume_unwind(Box::new("worker dies on purpose"));
        }
        let Task { run, sequence, .. } = task;
        DEQUE_JOB.with(|flag| flag.set(false));
        // A panic in `then` (outside the job's own containment) lands here.
        let outcome = run_observed(&pool, slot, waited, run);
        let mut st = lock(&pool.state);
        st.record(outcome, waited);
        let next = sequence.is_some_and(|key| st.advance(&key));
        drop(st);
        if next {
            // This worker loops and may take it itself; another idle one
            // may take it if this one is slower to come back.
            pool.sleepers.notify();
        }
    }
}

/// A searcher found a job: it stops searching and, if it was the last
/// searcher and more jobs wait, wakes the next one (the wake-up ramps one
/// worker at a time instead of all at once).
#[cfg(not(target_arch = "wasm32"))]
fn found_work(pool: &Pool, queued: usize) {
    if pool.sleepers.stop_searching() && (queued > 0 || pool.local_len.load(Ordering::SeqCst) > 0) {
        pool.sleepers.notify();
    }
}

/// Runs one job with panic containment and, while `iron-observe` is
/// enabled, reports its run time and queue wait there (one relaxed load
/// otherwise).
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn run_observed(pool: &Pool, slot: usize, waited: Duration, run: Run) -> Outcome {
    PUSHED.with(|pushed| pushed.set(false));
    let observer = crate::observe::global();
    let start = observer.is_enabled().then(crate::observe::now_ms);
    let outcome =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or(Outcome::Panicked);
    if let Some(start) = start {
        let (queue, base) = match pool.config.kind {
            TaskKind::Io if pool.config.name == REALTIME_IO_THREAD_NAME => ("io-rt", 501u64),
            TaskKind::Io => ("io", 1u64),
            TaskKind::Compute => ("compute", 1001u64),
        };
        observer.job(
            "job",
            queue,
            base + slot as u64,
            start,
            crate::observe::now_ms(),
            waited.as_secs_f64() * 1000.0,
        );
    }
    outcome
}
