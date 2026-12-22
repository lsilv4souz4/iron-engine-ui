//! Spawn API: submits work to the executors and returns the reply.
use super::*;

/// Why [`spawn_with`] did not accept a job. The job was not run; its `then`
/// already ran, on the calling thread, and no reply exists.
///
/// A dedicated type instead of `io::Error`: a full queue is back-pressure the
/// caller handles (drop a progress update, retry later), not an OS error.
/// `From<SpawnError> for io::Error` keeps `?` working in I/O code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SpawnError {
    /// The executor already holds its capacity of jobs not yet started.
    Full(TaskKind),
    /// The executor has no thread and the system refused to create one.
    NoThread(TaskKind),
}

impl std::fmt::Display for SpawnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Full(kind) => write!(f, "{} executor queue is full", kind.as_str()),
            Self::NoThread(kind) => {
                write!(f, "{} executor could not start a thread", kind.as_str())
            }
        }
    }
}
impl std::error::Error for SpawnError {}

impl From<SpawnError> for std::io::Error {
    fn from(error: SpawnError) -> Self {
        let kind = match error {
            SpawnError::Full(_) => std::io::ErrorKind::WouldBlock,
            SpawnError::NoThread(_) => std::io::ErrorKind::Other,
        };
        std::io::Error::new(kind, error)
    }
}

/// Runs `job` on the executor chosen by `traits` and answers through a
/// [`Reply`]. `then` runs on the worker right after the answer is available,
/// also when `job` panics (the reply then resolves as
/// [`ReplyError::Dropped`](crate::conductor::ReplyError::Dropped)); pass a cheap
/// notification such as [`MainHandle::wake`].
///
/// Results go back to the UI through the main conductor: `then` wakes it, a
/// job posts to a [`MainHandle`], writes a `RemoteSignal`, or use
/// [`spawn_with_main`].
///
/// [`TaskKind::Compute`] jobs must never block: a compute job waiting on
/// disk, a lock or a channel holds one of few threads and slows every other
/// computation. Nothing detects it; route such work through
/// [`Traits::io`].
///
/// A refused job ([`SpawnError`]) is dropped unrun: its `then` runs on the
/// calling thread before this returns.
///
/// ```
/// use iron_engine_runtime::conductor::{spawn_with, Traits};
/// use std::time::Duration;
///
/// let sum = spawn_with(Traits::compute(), || (1..=100u32).sum::<u32>(), || {})?;
/// assert_eq!(sum.recv_timeout(Duration::from_secs(5)), Ok(5050));
/// # Ok::<(), iron_engine_runtime::conductor::SpawnError>(())
/// ```
#[track_caller]
pub fn spawn_with<R: Send + 'static>(
    traits: Traits,
    job: impl FnOnce() -> R + Send + 'static,
    then: impl FnOnce() + Send + 'static,
) -> Result<Reply<R>, SpawnError> {
    submit_to(global_for(&traits), traits, None, job, then)
}

impl crate::conductor::TaskScope {
    /// Starts `job` on behalf of this scope: the work is skipped if the scope
    /// is dropped, cancelled or [renewed](crate::conductor::TaskScope::renew)
    /// before it starts, and `job` gets the token to stop between steps once
    /// it runs. The owned counterpart of [`spawn_with`], for work done for a
    /// widget (a query, a comparison, data for a block).
    ///
    /// A skipped job answers [`ReplyError::Dropped`](crate::conductor::ReplyError::Dropped);
    /// `then` runs in every case.
    #[track_caller]
    pub fn spawn<R: Send + 'static>(
        &self,
        traits: Traits,
        job: impl FnOnce(&CancellationToken) -> R + Send + 'static,
        then: impl FnOnce() + Send + 'static,
    ) -> Result<Reply<R>, SpawnError> {
        let token = self.token();
        let inner = token.clone();
        spawn_with_token(traits, token, move || job(&inner), then)
    }
}

/// [`spawn_with`] that skips `job` if `token` is cancelled before it starts:
/// the reply resolves as [`ReplyError::Dropped`](crate::conductor::ReplyError::Dropped)
/// and `then` still runs. A job already running is not interrupted; check
/// the token inside it between steps.
#[track_caller]
pub fn spawn_with_token<R: Send + 'static>(
    traits: Traits,
    token: CancellationToken,
    job: impl FnOnce() -> R + Send + 'static,
    then: impl FnOnce() + Send + 'static,
) -> Result<Reply<R>, SpawnError> {
    submit_to(global_for(&traits), traits, Some(token), job, then)
}

/// Runs `job` on the executor chosen by `traits`, then posts
/// `on_main(ctx, result)` to the UI thread through `main` on the
/// [`Priority::Normal`](crate::conductor::Priority::Normal) lane.
///
/// The returned reply tells whether the post was accepted: `Ok(Ok(()))`
/// once queued, `Ok(Err(MailboxError::Full))` when the normal lane was full
/// (the result is then dropped), `Err(ReplyError::Dropped)` when `job`
/// panicked. Most callers ignore it.
///
/// ```
/// use iron_engine_runtime::conductor::{spawn_with_main, DrainBudget, MainConductor, Traits};
/// use std::time::Duration;
///
/// struct Ui { thumbnails: usize }
/// let main = MainConductor::<Ui>::new(64);
/// let posted = spawn_with_main(
///     Traits::compute(),
///     &main.handle(),
///     || vec![0u8; 64 * 64], // decode a thumbnail
///     |ui: &mut Ui, pixels| ui.thumbnails += usize::from(!pixels.is_empty()),
/// )?;
/// assert_eq!(posted.recv_timeout(Duration::from_secs(5)), Ok(Ok(())));
/// let mut ui = Ui { thumbnails: 0 };
/// main.drain(&mut ui, DrainBudget::default());
/// assert_eq!(ui.thumbnails, 1);
/// # Ok::<(), iron_engine_runtime::conductor::SpawnError>(())
/// ```
#[track_caller]
pub fn spawn_with_main<C: ?Sized + 'static, R: Send + 'static>(
    traits: Traits,
    main: &MainHandle<C>,
    job: impl FnOnce() -> R + Send + 'static,
    on_main: impl FnOnce(&mut C, R) + Send + 'static,
) -> Result<Reply<Result<(), MailboxError>>, SpawnError> {
    let main = main.clone();
    spawn_with(
        traits,
        move || {
            let value = job();
            main.post(move |ctx| on_main(ctx, value))
        },
        || {},
    )
}

/// Wraps `job` and `then` for `pool`. The reply resolves before `then` runs,
/// whether the job answered, panicked, was cancelled or was refused.
#[track_caller]
pub(crate) fn submit_to<R: Send + 'static>(
    pool: &Arc<Pool>,
    traits: Traits,
    token: Option<CancellationToken>,
    job: impl FnOnce() -> R + Send + 'static,
    then: impl FnOnce() + Send + 'static,
) -> Result<Reply<R>, SpawnError> {
    /// Fields drop in order, also when the task is dropped unrun (refused):
    /// the reply resolves before `then` runs.
    struct Answer<R, G: FnOnce()> {
        tx: ReplySender<R>,
        then: Then<G>,
    }
    let (tx, rx): (ReplySender<R>, Reply<R>) = Reply::channel();
    let answer = Answer {
        tx,
        then: Then(Some(then)),
    };
    let origin = std::any::type_name_of_val(&job);
    let kind = pool.config.kind;
    // One operation per job while a recording is on: it runs current on
    // the worker, so what the job posts to the UI thread carries it.
    let (op, owned) = crate::conductor::operation::begin_job();
    let owned_op = if owned { op } else { 0 };
    let run: Run = Box::new(move || {
        super::cooperative::note_origin(origin);
        // Declared first, dropped last: the reply resolves before `then`.
        let Answer { tx, then } = answer;
        let _then = then;
        let tx = tx;
        if token.as_ref().is_some_and(CancellationToken::is_cancelled) {
            crate::conductor::operation::end(owned_op, "cancelled");
            drop(tx);
            return Outcome::Cancelled;
        }
        crate::conductor::operation::job_started(op);
        // Named in `running_jobs` while it runs.
        let running = crate::conductor::running::Running::start(origin, kind, token.as_ref());
        let outcome = crate::conductor::operation::with_current(op, || {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
        });
        drop(running);
        crate::conductor::operation::job_ended(op);
        crate::conductor::operation::end(
            owned_op,
            if outcome.is_ok() {
                "completed"
            } else {
                "panicked"
            },
        );
        // It ran to the end although its token was cancelled meanwhile.
        if let Some(past) = token.as_ref().and_then(CancellationToken::cancelled_for) {
            crate::conductor::cancel::note_late_cancel(origin, past);
        }
        match outcome {
            Ok(value) => {
                tx.send(value);
                Outcome::Completed
            }
            // `tx` drops at the end of the closure: the reply resolves as
            // dropped, then `then` runs.
            Err(_) => Outcome::Panicked,
        }
    });
    if let Err(error) = pool.submit(traits.priority, traits.sequence, run) {
        crate::conductor::operation::end(owned_op, "rejected");
        return Err(error);
    }
    Ok(rx)
}
