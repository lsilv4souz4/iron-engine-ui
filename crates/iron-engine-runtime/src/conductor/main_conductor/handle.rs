//! Work-posting handle for the UI: post, ask, wake and now.
use super::*;

/// `Send + Sync` handle any thread uses to ask the UI thread for work on its
/// context `C` (for example the application host).
#[must_use = "a handle only posts work; dropping it unused does nothing"]
pub struct MainHandle<C: ?Sized> {
    pub(super) shared: Arc<Shared<C>>,
}

impl<C: ?Sized> Clone for MainHandle<C> {
    fn clone(&self) -> Self {
        Self {
            shared: self.shared.clone(),
        }
    }
}
impl<C: ?Sized> std::fmt::Debug for MainHandle<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MainHandle")
            .field("pending", &self.shared.pending())
            .finish()
    }
}

impl<C: ?Sized + 'static> MainHandle<C> {
    /// Queues `job` on the [`Priority::Normal`] lane. Fails with
    /// [`MailboxError::Full`] when that lane is at capacity: user commands
    /// are refused, never silently dropped.
    #[track_caller]
    pub fn post(&self, job: impl FnOnce(&mut C) + Send + 'static) -> Result<(), MailboxError> {
        self.post_scoped_with(Priority::Normal, None, job)
    }
    /// Like [`post`](Self::post) on the given lane. Use
    /// [`Priority::Urgent`] for work that originates from the user.
    #[track_caller]
    pub fn post_with(
        &self,
        priority: Priority,
        job: impl FnOnce(&mut C) + Send + 'static,
    ) -> Result<(), MailboxError> {
        self.post_scoped_with(priority, None, job)
    }
    /// Like [`post`](Self::post), but the job is skipped if `token` is
    /// cancelled before it runs (for example because its widget unmounted).
    #[track_caller]
    pub fn post_scoped(
        &self,
        token: Option<CancellationToken>,
        job: impl FnOnce(&mut C) + Send + 'static,
    ) -> Result<(), MailboxError> {
        self.post_scoped_with(Priority::Normal, token, job)
    }
    /// [`post_scoped`](Self::post_scoped) on the given lane.
    #[track_caller]
    pub fn post_scoped_with(
        &self,
        priority: Priority,
        token: Option<CancellationToken>,
        job: impl FnOnce(&mut C) + Send + 'static,
    ) -> Result<(), MailboxError> {
        self.shared.lane(priority).send(Envelope {
            job: Box::new(job),
            token,
            origin: job_origin(),
            operation: crate::conductor::operation::current(),
        })?;
        // During a drain the end of the drain wakes the host if work is
        // left (`remaining > 0`), like listeners and timers do: a job that
        // posts a job costs no extra wake-up, and with `drain_until_idle` the
        // new job runs in the same call. The `draining` flag is reset before
        // the backlog is counted, so a post from another thread is either
        // counted or sees the flag down and wakes by itself.
        if !self.shared.draining.load(Ordering::SeqCst) {
            self.wake();
        }
        Ok(())
    }
    /// Like [`post`](Self::post), but the job is skipped if it would start
    /// after `deadline` (a reaction that is useless once late).
    #[track_caller]
    pub fn post_before(
        &self,
        deadline: Deadline,
        job: impl FnOnce(&mut C) + Send + 'static,
    ) -> Result<(), MailboxError> {
        self.post(move |ctx| {
            if !deadline.is_expired() {
                job(ctx);
            }
        })
    }
    /// Runs `f` on the UI thread (normal lane) and returns its result
    /// through a [`Reply`].
    #[track_caller]
    pub fn ask<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut C) -> R + Send + 'static,
    ) -> Result<Reply<R>, MailboxError> {
        self.ask_with(Priority::Normal, f)
    }
    /// [`ask`](Self::ask) on the given lane.
    #[track_caller]
    pub fn ask_with<R: Send + 'static>(
        &self,
        priority: Priority,
        f: impl FnOnce(&mut C) -> R + Send + 'static,
    ) -> Result<Reply<R>, MailboxError> {
        let (tx, rx) = Reply::channel();
        self.post_with(priority, move |ctx| tx.send(f(ctx)))?;
        Ok(rx)
    }
    /// Asks the host to drain. Coalesced: only the first wake after a drain
    /// calls the notifier, so a burst of writes costs one event-loop wake-up
    /// and no allocation. The notifier is read under a shared lock: wakes
    /// from many threads never serialize on it.
    ///
    pub fn wake(&self) {
        if !self.shared.wake_pending.swap(true, Ordering::AcqRel) {
            let notifier = read(&self.shared.notifier).clone();
            if let Some(notifier) = notifier {
                notifier();
            }
        }
    }
    /// Number of jobs waiting to be drained, both lanes together.
    pub fn pending(&self) -> usize {
        self.shared.pending()
    }
    /// Jobs waiting on one lane.
    pub fn pending_with(&self, priority: Priority) -> usize {
        self.shared.lane(priority).len()
    }
    /// Current reading of the conductor's clock (virtual under a
    /// [`TestRuntime`](crate::conductor::TestRuntime)).
    pub fn now(&self) -> Duration {
        self.shared.clock.now()
    }
}
