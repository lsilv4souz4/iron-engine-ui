//! UI timers: run_after, interval and scheduling.
use super::*;

impl<C: ?Sized + 'static> MainHandle<C> {
    /// Runs `job` once on the UI thread, `delay` from now, as a job of the
    /// drain. The host sleeps until then (no thread, no polling). Dropping
    /// the returned handle cancels it; [`TaskHandle::detach`] lets it fire
    /// unowned. Fails with [`MailboxError::Full`] when the timer queue (as
    /// large as a lane) is full, [`MailboxError::Closed`] once the
    /// conductor is gone.
    ///
    /// ```
    /// use iron_engine_runtime::conductor::{DrainBudget, MainConductor, MailboxError};
    /// use std::time::Duration;
    ///
    /// let main = MainConductor::<Vec<&str>>::new(16);
    /// let _timer = main.handle().run_after(Duration::ZERO, |log| log.push("disparou"))?;
    /// let mut log = Vec::new();
    /// main.drain_until_idle(&mut log, DrainBudget::default());
    /// assert_eq!(log, ["disparou"]);
    /// # Ok::<(), MailboxError>(())
    /// ```
    pub fn run_after(
        &self,
        delay: Duration,
        job: impl FnOnce(&mut C) + Send + 'static,
    ) -> Result<TaskHandle, MailboxError> {
        self.schedule(None, delay, TimerJob::Once(Box::new(job)), TimerKind::Once)
    }
    /// [`run_after`](Self::run_after) cancelled also with `token` (a child
    /// token is used, so cancelling the timer leaves `token` alone).
    pub fn run_after_scoped(
        &self,
        token: &CancellationToken,
        delay: Duration,
        job: impl FnOnce(&mut C) + Send + 'static,
    ) -> Result<TaskHandle, MailboxError> {
        self.schedule(
            Some(token),
            delay,
            TimerJob::Once(Box::new(job)),
            TimerKind::Once,
        )
    }
    /// Runs `job` every `period` (at least [`MIN_PERIOD`]), first after one
    /// period, until the handle is dropped or cancelled. Missed ticks are
    /// coalesced: after a stall the job runs once and the next tick keeps
    /// the original phase.
    pub fn interval(
        &self,
        period: Duration,
        job: impl FnMut(&mut C) + Send + 'static,
    ) -> Result<TaskHandle, MailboxError> {
        let period = period.max(MIN_PERIOD);
        self.schedule(
            None,
            period,
            TimerJob::Every(Box::new(job), period),
            TimerKind::Interval,
        )
    }
    /// [`interval`](Self::interval) cancelled also with `token`.
    pub fn interval_scoped(
        &self,
        token: &CancellationToken,
        period: Duration,
        job: impl FnMut(&mut C) + Send + 'static,
    ) -> Result<TaskHandle, MailboxError> {
        let period = period.max(MIN_PERIOD);
        self.schedule(
            Some(token),
            period,
            TimerJob::Every(Box::new(job), period),
            TimerKind::Interval,
        )
    }
    pub(super) fn schedule(
        &self,
        parent: Option<&CancellationToken>,
        delay: Duration,
        job: TimerJob<C>,
        kind: TimerKind,
    ) -> Result<TaskHandle, MailboxError> {
        let now = self.shared.clock.now();
        self.schedule_at(parent, now, now.saturating_add(delay), job, kind)
    }
    pub(super) fn schedule_at(
        &self,
        parent: Option<&CancellationToken>,
        now: Duration,
        at: Duration,
        job: TimerJob<C>,
        kind: TimerKind,
    ) -> Result<TaskHandle, MailboxError> {
        if self.shared.is_closed() {
            return Err(MailboxError::Closed);
        }
        let token = timer_token(parent);
        let requested = match &job {
            TimerJob::Every(_, period) => *period,
            TimerJob::Once(_) => at.saturating_sub(now),
        };
        let entry = TimerEntry {
            job,
            token: token.clone(),
            kind,
            requested,
        };
        let (id, earliest) = lock(&self.shared.timers).schedule(at, entry)?;
        // The host sleeps until the old earliest deadline (or forever): make
        // it recompute. Inside a drain it reads the deadline from the
        // report anyway (drain contract).
        if earliest && !self.shared.draining.load(Ordering::SeqCst) {
            self.wake();
        }
        Ok(timer_handle(Arc::downgrade(&self.shared.timers), id, token))
    }
}
