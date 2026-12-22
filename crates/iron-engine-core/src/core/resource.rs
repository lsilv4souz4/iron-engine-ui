//! Async state for the UI. [`AsyncState`] is the value of a loading
//! piece of data; [`Resource`] loads it on a worker for its owner and writes
//! the answer back on the UI thread, dropping answers of loads that were
//! superseded or cancelled.
//!
//! ```
//! use iron_engine_core::core::conductor::{HeadlessHost, Traits};
//! use iron_engine_core::core::resource::{AsyncState, Resource};
//!
//! let mut host = HeadlessHost::new();
//! let user: Resource<String, String> = Resource::new(&host.handle());
//! user.load(Traits::io(), |_token| Ok("Ana".to_owned()))?;
//! assert!(user.is_loading());
//! // The worker answers; the UI thread applies it on its next drain.
//! while user.is_loading() {
//!     host.drain();
//!     std::thread::yield_now();
//! }
//! assert_eq!(user.state(), AsyncState::Data("Ana".to_owned()));
//! # Ok::<(), iron_engine_core::core::resource::LoadError>(())
//! ```

use crate::core::conductor::{
    spawn_with_token, CancellationToken, Coalesced, MainContext, MainHandle, SpawnError,
    TaskHandle, TaskScope, Traits,
};
use crate::core::graph::{batch, Signal};
use crate::core::operation::{self, Op, Origin};
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The value of data that loads asynchronously.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AsyncState<T, E> {
    /// Nothing was asked for yet.
    #[default]
    Idle,
    /// A load is running.
    Loading,
    /// The last load answered with data.
    Data(T),
    /// The last load failed.
    Error(E),
}

impl<T, E> AsyncState<T, E> {
    /// True while a load is running.
    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }
    /// The data, when the last load succeeded.
    pub fn data(&self) -> Option<&T> {
        match self {
            Self::Data(value) => Some(value),
            _ => None,
        }
    }
    /// The error, when the last load failed.
    pub fn error(&self) -> Option<&E> {
        match self {
            Self::Error(error) => Some(error),
            _ => None,
        }
    }
    /// Maps the data, keeping the other states.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> AsyncState<U, E> {
        match self {
            Self::Idle => AsyncState::Idle,
            Self::Loading => AsyncState::Loading,
            Self::Data(value) => AsyncState::Data(f(value)),
            Self::Error(error) => AsyncState::Error(error),
        }
    }
    /// Borrows the contents.
    pub fn as_ref(&self) -> AsyncState<&T, &E> {
        match self {
            Self::Idle => AsyncState::Idle,
            Self::Loading => AsyncState::Loading,
            Self::Data(value) => AsyncState::Data(value),
            Self::Error(error) => AsyncState::Error(error),
        }
    }
}

impl<T, E> From<Result<T, E>> for AsyncState<T, E> {
    fn from(result: Result<T, E>) -> Self {
        match result {
            Ok(value) => Self::Data(value),
            Err(error) => Self::Error(error),
        }
    }
}

/// Why a load could not start. Nothing changed: the data, the state and a
/// load already in flight stay as they were.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoadError {
    /// The executor refused the job (its queue is full, or it has no thread).
    Refused(SpawnError),
    /// The UI thread's timer queue is full: the time limit of
    /// [`Resource::load_with_timeout`] could not be armed.
    NoTimer,
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(error) => write!(f, "the load was refused: {error}"),
            Self::NoTimer => write!(f, "the load's time limit could not be armed"),
        }
    }
}

impl std::error::Error for LoadError {}

/// How the last load of a [`Resource`] ended, or that one is running.
/// [`AsyncState`] says what to show; this says why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoadStatus {
    /// No load was asked for yet.
    #[default]
    Idle,
    /// A load is in flight.
    Loading,
    /// The last load answered with data (or the data was [set](Resource::set)).
    Loaded,
    /// The last load answered with an error.
    Failed,
    /// The last load was refused and never started ([`LoadError`]).
    Rejected,
    /// The last load was cancelled before it answered.
    Cancelled,
    /// The last load did not answer within its time limit.
    TimedOut,
}

/// How [`Resource::load_with_retry`] tries again after an error: up to
/// `attempts` tries in all, waiting `first_wait` before the second and twice
/// as long before each next one, never more than `max_wait`.
///
/// ```
/// use iron_engine_core::core::resource::Retry;
/// use std::time::Duration;
///
/// let retry = Retry::new(4).with_waits(Duration::from_millis(100), Duration::from_millis(300));
/// assert_eq!(retry.wait_before(2), Duration::from_millis(100));
/// assert_eq!(retry.wait_before(3), Duration::from_millis(200));
/// assert_eq!(retry.wait_before(4), Duration::from_millis(300));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retry {
    /// Tries in all, the first one included (0 counts as 1).
    pub attempts: u32,
    /// Wait before the second try.
    pub first_wait: Duration,
    /// Longest wait between two tries.
    pub max_wait: Duration,
}

impl Retry {
    /// `attempts` tries in all, waiting 250 ms before the second, doubling up
    /// to 8 s.
    pub const fn new(attempts: u32) -> Self {
        Self {
            attempts,
            first_wait: Duration::from_millis(250),
            max_wait: Duration::from_secs(8),
        }
    }
    /// The same tries with other waits.
    pub const fn with_waits(self, first_wait: Duration, max_wait: Duration) -> Self {
        Self {
            first_wait,
            max_wait,
            ..self
        }
    }
    /// The wait before try number `attempt` (2 for the second); zero for the
    /// first.
    pub fn wait_before(&self, attempt: u32) -> Duration {
        if attempt < 2 {
            return Duration::ZERO;
        }
        let doublings = (attempt - 2).min(31);
        self.first_wait
            .saturating_mul(1_u32 << doublings)
            .min(self.max_wait)
    }
}

/// The work of a load that may run more than once.
type RetriedJob<T, E> = Box<dyn Fn(&CancellationToken) -> Result<T, E> + Send + Sync>;

/// A load with tries left: what each try needs to run the next one.
struct Retrying<T, E> {
    job: RetriedJob<T, E>,
    retry_if: Box<dyn Fn(&E) -> bool + Send + Sync>,
    retry: Retry,
    traits: Traits,
    inner: Arc<Inner<T, E>>,
    deliver: Coalesced<dyn MainContext>,
    handle: MainHandle,
}

impl<T, E> Retrying<T, E>
where
    T: Clone + PartialEq + Send + 'static,
    E: Clone + PartialEq + Send + 'static,
{
    /// Starts try number `n` of the load of `token`. An error worth another
    /// try arms a timer on the UI thread for the next one (no thread sleeps
    /// through the wait); the last error, or one not worth it, is the answer.
    fn attempt(
        self: Arc<Self>,
        token: CancellationToken,
        op: Op,
        n: u32,
    ) -> Result<(), SpawnError> {
        let work = token.clone();
        spawn_with_token(
            self.traits.clone(),
            token,
            move || {
                if work.is_cancelled() {
                    return;
                }
                let answer = (self.job)(&work);
                if work.is_cancelled() {
                    return;
                }
                if let Err(error) = &answer {
                    if n < self.retry.attempts
                        && (self.retry_if)(error)
                        && self.again(&work, op, n, error)
                    {
                        return;
                    }
                }
                self.inner.offer(&work, Outcome::Answer(answer), op);
                let _ = self.deliver.request();
            },
            || {},
        )
        .map(|_| ())
    }

    /// Arms the next try; false when the timer could not be armed (the
    /// error then stands as the answer).
    fn again(self: &Arc<Self>, work: &CancellationToken, op: Op, n: u32, error: &E) -> bool {
        let next = self.clone();
        let token = work.clone();
        let error = error.clone();
        let armed = self
            .handle
            .run_after_scoped(work, self.retry.wait_before(n + 1), move |_| {
                if token.is_cancelled() {
                    return;
                }
                let attempt = Signal::<u32>::from_raw(next.inner.attempt);
                if attempt.is_alive() {
                    attempt.set_if_changed(n + 1);
                }
                let inner = next.inner.clone();
                let deliver = next.deliver.clone();
                if op
                    .spawning(|| next.attempt(token.clone(), op, n + 1))
                    .is_err()
                {
                    // The next try could not start: the last error stands.
                    inner.offer(&token, Outcome::Answer(Err(error)), op);
                    let _ = deliver.request();
                }
            });
        armed.map(TaskHandle::detach).is_ok()
    }
}

/// What a load hands to the UI thread.
enum Outcome<T, E> {
    Answer(Result<T, E>),
    TimedOut,
}

/// An outcome waiting for the UI thread: the token of its load, what
/// happened and the load's record for the inspection.
type Arrived<T, E> = (CancellationToken, Outcome<T, E>, Op);

/// The part of a [`Resource`] its worker and its timer can reach. The signals
/// travel as raw keys and are only touched on the UI thread.
struct Inner<T, E> {
    state: (u32, u32),
    latest: (u32, u32),
    status: (u32, u32),
    attempt: (u32, u32),
    /// The outcome of the load in flight, with its token: one place, written
    /// once per load, read by the UI thread.
    inbox: Mutex<Option<Arrived<T, E>>>,
    /// The state shown before the load in flight started: what the screen
    /// goes back to when that load is cancelled or times out.
    previous: Mutex<AsyncState<T, E>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl<T, E> Inner<T, E>
where
    T: Clone + PartialEq + Send + 'static,
    E: Clone + PartialEq + Send + 'static,
{
    /// Keeps the first outcome of the load of `token`; a later one (the
    /// answer after the time limit, or the reverse) is dropped.
    fn offer(&self, token: &CancellationToken, outcome: Outcome<T, E>, op: Op) {
        let mut inbox = lock(&self.inbox);
        let taken = inbox
            .as_ref()
            .is_some_and(|(held, _, _)| !held.is_cancelled());
        if !taken && !token.is_cancelled() {
            *inbox = Some((token.clone(), outcome, op));
        }
    }
    /// On the UI thread: applies the outcome waiting in the inbox, if its
    /// load is still the wanted one. Data and state change in one batch.
    fn deliver(&self) {
        let Some((token, outcome, op)) = lock(&self.inbox).take() else {
            return;
        };
        if token.is_cancelled() {
            return;
        }
        let state = Signal::<AsyncState<T, E>>::from_raw(self.state);
        let latest = Signal::<Option<T>>::from_raw(self.latest);
        let status = Signal::<LoadStatus>::from_raw(self.status);
        if !state.is_alive() {
            return;
        }
        // The load is over: its token ends with it, so a second outcome of
        // the same load (an answer after the time limit) is not applied and
        // a job still running sees the cancellation.
        token.cancel();
        let ended = op.applying(|| {
            batch(|| match outcome {
                Outcome::Answer(Ok(value)) => {
                    latest.set_if_changed(Some(value.clone()));
                    state.set_if_changed(AsyncState::Data(value));
                    status.set_if_changed(LoadStatus::Loaded);
                    "loaded"
                }
                Outcome::Answer(Err(error)) => {
                    state.set_if_changed(AsyncState::Error(error));
                    status.set_if_changed(LoadStatus::Failed);
                    "failed"
                }
                Outcome::TimedOut => {
                    state.set_if_changed(lock(&self.previous).clone());
                    status.set_if_changed(LoadStatus::TimedOut);
                    "timed_out"
                }
            })
        });
        op.end(ended);
    }
}

/// Data loaded on a worker for its owner (a widget, a screen).
///
/// * [`load`](Self::load) cancels the load in flight, marks the state
///   `Loading` and runs the job on the executor chosen by `traits`. The job
///   gets a [`CancellationToken`] to stop between steps. A load that cannot
///   start answers with a [`LoadError`] and changes nothing.
/// * The answer is written on the UI thread (on the host's next drain) in
///   one batch: [`state`](Self::state) becomes `Data` or `Error` and
///   [`latest`](Self::latest) keeps the newest data. No reader sees one
///   without the other. The answer does not need a free place in the UI
///   queue: it waits in the resource and is handed over by a
///   [`Coalesced`] job.
/// * An answer of a load that was superseded, cancelled, timed out or whose
///   resource was dropped never arrives: the owned cancellation
///   (`TaskScope`) drops it, there is no generation number to compare.
/// * `Loading` only ever means "a load is in flight". A load that is
///   [cancelled](Self::cancel) or passes its
///   [time limit](Self::load_with_timeout) puts the state back to what it
///   was before, and [`status`](Self::status) tells why.
///
/// The state is a graph signal: reading it in a computed, effect or widget
/// prop tracks it. Dropping the resource cancels its work; its signals
/// belong to the owner current at creation.
pub struct Resource<T: Send + 'static, E: Send + 'static> {
    state: Signal<AsyncState<T, E>>,
    latest: Signal<Option<T>>,
    status: Signal<LoadStatus>,
    attempt: Signal<u32>,
    work: RefCell<TaskScope>,
    timer: RefCell<Option<TaskHandle>>,
    /// The load in flight, for the inspection.
    op: Cell<Op>,
    handle: MainHandle,
    inner: Arc<Inner<T, E>>,
    deliver: Coalesced<dyn MainContext>,
}

impl<T: Send + 'static, E: Send + 'static> std::fmt::Debug for Resource<T, E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resource").finish_non_exhaustive()
    }
}

impl<T, E> Resource<T, E>
where
    T: Clone + PartialEq + Send + 'static,
    E: Clone + PartialEq + Send + 'static,
{
    /// A resource in the `Idle` state that writes through `handle`, the UI
    /// thread's main handle. Its signals belong to the current owner.
    #[track_caller]
    pub fn new(handle: &MainHandle) -> Self {
        let state = Signal::new(AsyncState::Idle);
        let latest = Signal::new(None);
        let status = Signal::new(LoadStatus::Idle);
        let attempt = Signal::new(0_u32);
        let inner = Arc::new(Inner {
            state: state.raw(),
            latest: latest.raw(),
            status: status.raw(),
            attempt: attempt.raw(),
            inbox: Mutex::new(None),
            previous: Mutex::new(AsyncState::Idle),
        });
        let deliver = {
            let inner = inner.clone();
            handle.coalesced(move |_| inner.deliver())
        };
        Self {
            state,
            latest,
            status,
            attempt,
            work: RefCell::new(TaskScope::new()),
            timer: RefCell::new(None),
            op: Cell::new(Op::default()),
            handle: handle.clone(),
            inner,
            deliver,
        }
    }

    /// Starts a load, cancelling the one in flight.
    ///
    /// # Errors
    ///
    /// [`LoadError::Refused`] when the executor did not take the job. Nothing
    /// changes then: the state is not `Loading` because of this call, and a
    /// load already in flight goes on. [`status`](Self::status) becomes
    /// [`LoadStatus::Rejected`] unless a load is in flight.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn load(
        &self,
        traits: Traits,
        job: impl FnOnce(&CancellationToken) -> Result<T, E> + Send + 'static,
    ) -> Result<(), LoadError> {
        self.start_once(traits, None, job, operation::origin())
    }

    /// [`load`](Self::load) with a time limit. When the answer does not come
    /// within `limit`, the load is cancelled, the state goes back to what it
    /// was before the load and [`status`](Self::status) becomes
    /// [`LoadStatus::TimedOut`]. A job stuck in a blocking call cannot be
    /// stopped from outside: it may go on until it returns, but its answer
    /// is no longer wanted and is dropped.
    ///
    /// # Errors
    ///
    /// As [`load`](Self::load), and [`LoadError::NoTimer`] when the limit
    /// could not be armed (the load is then not started).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn load_with_timeout(
        &self,
        traits: Traits,
        limit: Duration,
        job: impl FnOnce(&CancellationToken) -> Result<T, E> + Send + 'static,
    ) -> Result<(), LoadError> {
        self.start_once(traits, Some(limit), job, operation::origin())
    }

    /// [`load`](Self::load) that tries again after an error for which
    /// `retry_if` says another try may help (a dropped connection, a busy
    /// server; not "not found"), as [`Retry`] says. The state stays
    /// `Loading` through the tries and [`attempt`](Self::attempt) tells
    /// which one runs. The waits are timers of the UI thread: no thread sleeps
    /// through them, and cancelling the load (or dropping the resource) also
    /// cancels the next try. The answer is the first data, or the last error.
    ///
    /// # Errors
    ///
    /// As [`load`](Self::load), for the first try. A later try that cannot
    /// start ends the load with the last error.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn load_with_retry(
        &self,
        traits: Traits,
        retry: Retry,
        retry_if: impl Fn(&E) -> bool + Send + Sync + 'static,
        job: impl Fn(&CancellationToken) -> Result<T, E> + Send + Sync + 'static,
    ) -> Result<(), LoadError> {
        let retrying = Arc::new(Retrying {
            job: Box::new(job),
            retry_if: Box::new(retry_if),
            retry,
            traits,
            inner: self.inner.clone(),
            deliver: self.deliver.clone(),
            handle: self.handle.clone(),
        });
        self.start(None, operation::origin(), move |token, op| {
            retrying.attempt(token, op, 1)
        })
    }

    fn start_once(
        &self,
        traits: Traits,
        limit: Option<Duration>,
        job: impl FnOnce(&CancellationToken) -> Result<T, E> + Send + 'static,
        origin: Origin,
    ) -> Result<(), LoadError> {
        let inner = self.inner.clone();
        let deliver = self.deliver.clone();
        self.start(limit, origin, move |token, op| {
            // One token for the whole load: the job reads it, the time limit
            // and the delivery end it.
            let work = token.clone();
            spawn_with_token(
                traits,
                token,
                move || {
                    if work.is_cancelled() {
                        return;
                    }
                    let answer = job(&work);
                    if work.is_cancelled() {
                        return;
                    }
                    inner.offer(&work, Outcome::Answer(answer), op);
                    let _ = deliver.request();
                },
                || {},
            )
            .map(|_| ())
        })
    }

    /// Starts a load whose work `spawn` sends to an executor with the load's
    /// token and record.
    fn start(
        &self,
        limit: Option<Duration>,
        origin: Origin,
        spawn: impl FnOnce(CancellationToken, Op) -> Result<(), SpawnError>,
    ) -> Result<(), LoadError> {
        let op = Op::begin("load", origin);
        // The new load gets a scope of its own; it replaces the current one
        // only once it is under way, so a refusal leaves everything alone.
        let next = TaskScope::new();
        let token = next.token();
        let timer = match limit {
            None => None,
            Some(limit) => {
                let inner = self.inner.clone();
                let token = token.clone();
                let armed = self
                    .handle
                    .run_after_scoped(&token.clone(), limit, move |_| {
                        inner.offer(&token, Outcome::TimedOut, op);
                        inner.deliver();
                    });
                match armed {
                    Ok(timer) => Some(timer),
                    Err(_) => {
                        op.end("rejected");
                        return Err(self.rejected(LoadError::NoTimer));
                    }
                }
            }
        };
        // The job is the load's own work: its times are the load's.
        let spawned = op.spawning(|| spawn(token, op));
        if let Err(error) = spawned {
            drop(timer);
            op.end("rejected");
            return Err(self.rejected(LoadError::Refused(error)));
        }
        let shown = self.state.get_untracked();
        if !shown.is_loading() {
            *lock(&self.inner.previous) = shown;
        }
        self.op.replace(op).end("superseded");
        // Replacing the scope cancels the load in flight; replacing the timer
        // disarms its limit.
        *self.work.borrow_mut() = next;
        *self.timer.borrow_mut() = timer;
        batch(|| {
            self.state.set_if_changed(AsyncState::Loading);
            self.status.set_if_changed(LoadStatus::Loading);
            self.attempt.set_if_changed(1);
        });
        Ok(())
    }

    /// A load that could not start: only the status tells, and only when no
    /// load is in flight (that one is still the truth).
    fn rejected(&self, error: LoadError) -> LoadError {
        if self.status.get_untracked() != LoadStatus::Loading {
            self.status.set_if_changed(LoadStatus::Rejected);
        }
        error
    }

    /// Cancels the load in flight. The state goes back to what it was before
    /// that load (the data or error shown then, or `Idle`) and
    /// [`status`](Self::status) becomes [`LoadStatus::Cancelled`]. Without a
    /// load in flight nothing changes.
    pub fn cancel(&self) {
        if self.stop() {
            batch(|| {
                self.state
                    .set_if_changed(lock(&self.inner.previous).clone());
                self.status.set_if_changed(LoadStatus::Cancelled);
            });
        }
    }

    /// Ends the load in flight without touching the signals. True when there
    /// was one.
    fn stop(&self) -> bool {
        self.work.borrow_mut().renew();
        drop(self.timer.borrow_mut().take());
        drop(lock(&self.inner.inbox).take());
        self.op.take().end("cancelled");
        self.status.get_untracked() == LoadStatus::Loading
    }

    /// Sets the data directly (a cached value, an optimistic update),
    /// cancelling the load in flight.
    pub fn set(&self, value: T) {
        let _ = self.stop();
        batch(|| {
            self.latest.set_if_changed(Some(value.clone()));
            self.state.set_if_changed(AsyncState::Data(value));
            self.status.set_if_changed(LoadStatus::Loaded);
        });
    }

    /// The current state (tracked).
    pub fn state(&self) -> AsyncState<T, E> {
        self.state.try_get().unwrap_or_default()
    }

    /// True while a load is in flight (tracked).
    pub fn is_loading(&self) -> bool {
        self.state.with(AsyncState::is_loading)
    }

    /// How the last load ended, or that one is running (tracked).
    pub fn status(&self) -> LoadStatus {
        self.status.try_get().unwrap_or_default()
    }

    /// The newest data, also while a new load runs or after a failed one
    /// (tracked): what a screen keeps showing while it refreshes.
    pub fn latest(&self) -> Option<T> {
        self.latest.try_get().flatten()
    }

    /// The state signal, for props and computeds.
    pub fn signal(&self) -> Signal<AsyncState<T, E>> {
        self.state
    }

    /// The status signal, for props and computeds.
    pub fn status_signal(&self) -> Signal<LoadStatus> {
        self.status
    }

    /// The try of the last load (1 for the first; more only with
    /// [`load_with_retry`](Self::load_with_retry)), 0 before any load
    /// (tracked).
    pub fn attempt(&self) -> u32 {
        self.attempt.try_get().unwrap_or_default()
    }

    /// The attempt signal, for props and computeds.
    pub fn attempt_signal(&self) -> Signal<u32> {
        self.attempt
    }
}
