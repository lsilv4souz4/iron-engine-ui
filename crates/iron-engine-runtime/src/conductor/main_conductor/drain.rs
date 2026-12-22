//! UI drain: rounds, priorities and budget.
use super::*;

impl<C: ?Sized + 'static> MainConductor<C> {
    /// Runs, in this order, the queued [`Priority::Urgent`] jobs, the due
    /// timers, the woken listeners and the [`Priority::Normal`] jobs,
    /// within `budget`. Work added while draining waits for the next drain,
    /// so "a job that posts a job" cannot loop forever inside one frame. A
    /// nested call is a no-op.
    ///
    /// **Drain contract.** After every drain the host must take its next
    /// sleep deadline from [`DrainReport::next_deadline`] (or call
    /// [`next_deadline`](Self::next_deadline)): a timer scheduled by a job
    /// during the drain does not wake the host, precisely because the host
    /// recomputes right after.
    pub fn drain(&self, ctx: &mut C, budget: DrainBudget) -> DrainReport {
        self.drain_rounds(ctx, budget, 1)
    }
    /// Like [`drain`](Self::drain), but jobs posted by the drained jobs (and
    /// by their signal listeners) run in further rounds of the same call, in
    /// FIFO order per lane, while the shared `budget` lasts. The host uses
    /// it so that "a job that posts a job" costs one wake-up and one redraw.
    /// A job that keeps re-posting itself still stops at the budget. An
    /// urgent job posted during a round runs at the start of the next one; a
    /// normal job posted during a round never jumps ahead of the urgent
    /// ones already queued.
    pub fn drain_until_idle(&self, ctx: &mut C, budget: DrainBudget) -> DrainReport {
        self.drain_rounds(ctx, budget, usize::MAX)
    }
    /// True while a drain runs on this thread.
    pub fn is_draining(&self) -> bool {
        self.draining.get()
    }
    /// True when a timer was scheduled, fired, re-armed or removed since
    /// the last drain computed [`DrainReport::next_deadline`] (one atomic
    /// read, no lock). While false, that deadline is still exact; when
    /// true, ask [`next_deadline`](Self::next_deadline) again.
    pub fn timers_changed_since_drain(&self) -> bool {
        self.shared.timer_epoch.load(Ordering::Acquire) != self.drained_epoch.get()
    }
    pub(super) fn backlog(&self) -> usize {
        let due = lock(&self.shared.timers).due_count(self.shared.clock.now());
        due + lock(&self.shared.ready).len() + self.shared.pending()
    }
    /// Runs up to `count` queued jobs of `lane`, taken from the queue under
    /// one lock; true when the budget ended first. Jobs not run (budget, or
    /// a panicking job) go back to the front of the lane, in order.
    pub(super) fn run_lane(
        &self,
        lane: &Mailbox<Envelope<C>>,
        count: usize,
        ctx: &mut C,
        report: &mut DrainReport,
        spent: &dyn Fn(&DrainReport) -> bool,
    ) -> bool {
        struct Batch<'a, C: ?Sized> {
            lane: &'a Mailbox<Envelope<C>>,
            jobs: VecDeque<Envelope<C>>,
            home: &'a std::cell::Cell<VecDeque<Envelope<C>>>,
        }
        impl<C: ?Sized> Drop for Batch<'_, C> {
            fn drop(&mut self) {
                self.lane.put_front(&mut self.jobs);
                // The buffer goes home to be reused by the next round.
                self.home.set(std::mem::take(&mut self.jobs));
            }
        }
        if count == 0 {
            return false;
        }
        let mut batch = Batch {
            lane,
            jobs: self.batch.take(),
            home: &self.batch,
        };
        lane.take_front(count, &mut batch.jobs);
        while !batch.jobs.is_empty() {
            if spent(report) {
                return true;
            }
            let Some(envelope) = batch.jobs.pop_front() else {
                break;
            };
            lane.finish_one();
            if envelope
                .token
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
            {
                report.skipped_cancelled += 1;
            } else {
                if let Some(origin) = envelope.origin {
                    let mut origins = self.origins.borrow_mut();
                    if origins.len() < JOB_ORIGIN_CAPACITY && !origins.contains(&origin) {
                        origins.push(origin);
                    }
                }
                crate::conductor::operation::with_current(envelope.operation, || {
                    (envelope.job)(ctx)
                });
                report.ran += 1;
            }
        }
        false
    }
    /// Runs the earliest timer due at `now`; false when none is.
    fn run_due_timer(&self, now: Duration, ctx: &mut C, report: &mut DrainReport) -> bool {
        let Some(timer) = lock(&self.shared.timers).pop_due(now) else {
            return false;
        };
        match run_timer(&self.shared.timers, &self.shared.clock, timer, ctx) {
            Some(fire) => {
                report.ran += 1;
                // Cloned out of the cell: the observer may replace itself.
                let observer = self.observer.borrow().clone();
                if let Some(observer) = observer {
                    observer(&fire);
                }
            }
            None => report.skipped_cancelled += 1,
        }
        true
    }
    pub(super) fn drain_rounds(
        &self,
        ctx: &mut C,
        budget: DrainBudget,
        rounds: usize,
    ) -> DrainReport {
        if self.draining.replace(true) {
            return DrainReport {
                nested: true,
                remaining: self.backlog(),
                ..DrainReport::default()
            };
        }
        // Reset even if a job panics, so the conductor stays usable. Posts,
        // listeners and timers made during a drain leave the wake-up to its
        // end; when a job panics that end never comes, so the reset wakes
        // the host instead (at worst one empty drain).
        struct Reset<'a, C: ?Sized + 'static>(&'a std::cell::Cell<bool>, &'a Arc<Shared<C>>);
        impl<C: ?Sized + 'static> Drop for Reset<'_, C> {
            fn drop(&mut self) {
                self.0.set(false);
                self.1.draining.store(false, Ordering::SeqCst);
                if std::thread::panicking() {
                    MainHandle {
                        shared: self.1.clone(),
                    }
                    .wake();
                }
            }
        }
        self.shared.draining.store(true, Ordering::SeqCst);
        let _main_mark = crate::conductor::compute::MainDrainMark::enter();
        let reset = Reset(&self.draining, &self.shared);
        // Clear before reading so a post (or a bare wake) during the drain
        // calls the notifier again: wake-ups are coalesced, never lost.
        self.shared.wake_pending.store(false, Ordering::Release);
        let clock = &self.shared.clock;
        let start = clock.now();
        let mut report = DrainReport::default();
        // At least one job runs per drain, so a zero budget still makes
        // progress instead of being re-woken forever.
        let spent = |report: &DrainReport| {
            let ran = report.ran;
            // The clock is read after the first job and then every
            // CLOCK_CHECK_INTERVAL jobs, not after every job.
            ran >= 1
                && (ran >= budget.max_jobs
                    || ((ran == 1 || ran.is_multiple_of(CLOCK_CHECK_INTERVAL))
                        && clock.now().saturating_sub(start) >= budget.max_time))
        };
        // Which of the lower sources got a turn (or had nothing waiting).
        let (mut timers_served, mut listeners_served, mut normal_served) = (false, false, false);
        let mut round = 0;
        'drain: while round < rounds {
            round += 1;
            // What is there at the start of the round; work added by it
            // waits for the next round (or the next drain).
            let now = clock.now();
            let urgent = self.shared.urgent.len();
            let due = lock(&self.shared.timers).due_count(now);
            let woken = lock(&self.shared.ready).len();
            let available = self.shared.mailbox.len();
            if urgent + due + woken + available == 0 {
                break;
            }
            if self.run_lane(&self.shared.urgent, urgent, ctx, &mut report, &spent) {
                break 'drain;
            }
            timers_served |= due == 0;
            for _ in 0..due {
                if spent(&report) {
                    break 'drain;
                }
                timers_served = true;
                if !self.run_due_timer(now, ctx, &mut report) {
                    break;
                }
            }
            listeners_served |= woken == 0;
            for _ in 0..woken {
                if spent(&report) {
                    break 'drain;
                }
                listeners_served = true;
                let Some(listener) = lock(&self.shared.ready).pop_front() else {
                    break;
                };
                listener.run(ctx);
                report.ran += 1;
            }
            normal_served |= available == 0;
            let before = report.ran + report.skipped_cancelled;
            let ended = self.run_lane(&self.shared.mailbox, available, ctx, &mut report, &spent);
            normal_served |= report.ran + report.skipped_cancelled > before;
            if ended {
                break 'drain;
            }
        }
        // The budget ended on the lanes above: each source it did not reach
        // gets one turn, so sustained urgent work delays the rest and never
        // stops it. At most three jobs past the budget.
        let ran = report.ran;
        // A drain that found nothing has nobody to be fair to.
        let cut = report.ran + report.skipped_cancelled > 0;
        if cut && !timers_served {
            let _ = self.run_due_timer(clock.now(), ctx, &mut report);
        }
        if cut && !listeners_served {
            let listener = lock(&self.shared.ready).pop_front();
            if let Some(listener) = listener {
                listener.run(ctx);
                report.ran += 1;
            }
        }
        if cut && !normal_served {
            let _ = self.run_lane(&self.shared.mailbox, 1, ctx, &mut report, &|_| false);
        }
        report.past_budget = report.ran - ran;
        drop(reset);
        // One lock of the timer queue for the backlog and the deadline.
        let (due, (next_deadline, dead)) = {
            let mut timers = lock(&self.shared.timers);
            let due = timers.due_count(clock.now());
            let next = timers.next_deadline();
            self.drained_epoch
                .set(self.shared.timer_epoch.load(Ordering::Acquire));
            (due, next)
        };
        drop(dead);
        report.remaining = due + lock(&self.shared.ready).len() + self.shared.pending();
        report.next_deadline = next_deadline;
        if report.remaining > 0 {
            self.handle().wake();
        }
        report
    }
}
