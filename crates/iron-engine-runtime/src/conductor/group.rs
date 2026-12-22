//! Task groups: start N background jobs on the I/O or compute executor,
//! then take their results as they finish ([`TaskGroup::join_next`]), all
//! together ([`TaskGroup::join_all`], [`TaskGroup::join_all_on_main`]) or
//! the first success ([`TaskGroup::first_ok`]). Like Tokio's `JoinSet` or
//! Swift's task groups, on top of [`spawn_with_token`](crate::conductor::spawn_with_token).
//!
//! ```
//! use iron_engine_runtime::conductor::{block_on, TaskGroup, Traits};
//!
//! let mut group = TaskGroup::new(Traits::compute());
//! for n in 1..=4u64 {
//!     group.spawn(move |_token| n * n)?;
//! }
//! let squares = block_on(group.join_all());
//! assert_eq!(squares, Ok(vec![Ok(1), Ok(4), Ok(9), Ok(16)]));
//! # Ok::<(), iron_engine_runtime::conductor::SpawnError>(())
//! ```
//!
//! The group owns a [`CancellationToken`] (a child of the parent given to
//! [`TaskGroup::with_parent`]): [`TaskGroup::cancel`] or dropping the group
//! cancels it, so jobs not started yet are skipped (they answer
//! [`GroupError::Cancelled`]) and running jobs see it through the token they
//! receive. A panicking job answers [`GroupError::Panicked`]; nothing is
//! re-raised and the other jobs go on.
use crate::conductor::{
    lock, CancellationToken, MailboxError, MainHandle, Reply, ReplySender, SpawnError,
};
use crate::conductor::{spawn_with_token, Traits};
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

/// Why a job of a [`TaskGroup`] has no result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GroupError {
    /// The job panicked (contained; the worker went on).
    Panicked,
    /// The group was cancelled (or dropped) before the job started.
    Cancelled,
}

impl std::fmt::Display for GroupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Panicked => f.write_str("group job panicked"),
            Self::Cancelled => f.write_str("group job cancelled before it started"),
        }
    }
}
impl std::error::Error for GroupError {}

/// One job's result: its spawn index and what it answered.
pub type GroupResult<R> = (usize, Result<R, GroupError>);

type Finish<R> = Box<dyn FnOnce(Vec<Result<R, GroupError>>) + Send>;

/// Where results go once the group was consumed by a combinator.
enum Sink<R> {
    All {
        results: Vec<Option<Result<R, GroupError>>>,
        finish: Option<Finish<R>>,
    },
    First {
        errors: Vec<GroupError>,
        tx: Option<ReplySender<Result<R, Vec<GroupError>>>>,
        token: CancellationToken,
    },
}

/// Work to do once the state lock is released.
enum After<R> {
    Nothing,
    Wake(Waker),
    Finish(Finish<R>, Vec<Result<R, GroupError>>),
    First(
        ReplySender<Result<R, Vec<GroupError>>>,
        Result<R, Vec<GroupError>>,
    ),
}

impl<R> After<R> {
    fn run(self) {
        match self {
            Self::Nothing => {}
            Self::Wake(waker) => waker.wake(),
            Self::Finish(finish, results) => finish(results),
            Self::First(tx, result) => tx.send(result),
        }
    }
}

struct State<R> {
    done: VecDeque<GroupResult<R>>,
    outstanding: usize,
    /// Spawn indexes not answered yet ([`TaskGroup::running`]).
    open: Vec<usize>,
    waker: Option<Waker>,
    sink: Option<Sink<R>>,
}

struct Shared<R> {
    state: Mutex<State<R>>,
    /// The group's token, for [`TaskGroup::cancel_on_failure`].
    token: CancellationToken,
    /// Results that cancel the rest of the group; `None` keeps going.
    failure: Option<FailureTest<R>>,
}

/// Tells whether a job's result is a failure that cancels the group.
type FailureTest<R> = Box<dyn Fn(&R) -> bool + Send + Sync>;

impl<R> Shared<R> {
    fn deliver(&self, id: usize, result: Result<R, GroupError>) {
        if let Some(failed) = &self.failure {
            let failure = match &result {
                Ok(value) => failed(value),
                Err(error) => *error == GroupError::Panicked,
            };
            if failure {
                // Before the next job of a serial lane is taken.
                self.token.cancel();
            }
        }
        let after = {
            let mut st = lock(&self.state);
            st.outstanding = st.outstanding.saturating_sub(1);
            if let Some(at) = st.open.iter().position(|open| *open == id) {
                st.open.swap_remove(at);
            }
            match st.sink.take() {
                None => {
                    st.done.push_back((id, result));
                    st.waker.take().map_or(After::Nothing, After::Wake)
                }
                Some(sink) => {
                    let finished = st.outstanding == 0;
                    let (sink, after) = feed(sink, id, result, finished);
                    st.sink = sink;
                    after
                }
            }
        };
        after.run();
    }
}

/// Gives one result to `sink`; returns the sink to keep (if any) and what
/// to do after unlocking.
fn feed<R>(
    sink: Sink<R>,
    id: usize,
    result: Result<R, GroupError>,
    finished: bool,
) -> (Option<Sink<R>>, After<R>) {
    match sink {
        Sink::All {
            mut results,
            finish,
        } => {
            if let Some(slot) = results.get_mut(id) {
                *slot = Some(result);
            }
            finish_all(results, finish, finished)
        }
        Sink::First {
            mut errors,
            mut tx,
            token,
        } => {
            let after = match result {
                Ok(value) => match tx.take() {
                    Some(sender) => {
                        token.cancel();
                        After::First(sender, Ok(value))
                    }
                    None => After::Nothing,
                },
                Err(error) => {
                    errors.push(error);
                    match (finished, tx.take()) {
                        (true, Some(sender)) => {
                            After::First(sender, Err(std::mem::take(&mut errors)))
                        }
                        (_, sender) => {
                            tx = sender;
                            After::Nothing
                        }
                    }
                }
            };
            let keep = (!finished).then_some(Sink::First { errors, tx, token });
            (keep, after)
        }
    }
}

fn finish_all<R>(
    results: Vec<Option<Result<R, GroupError>>>,
    finish: Option<Finish<R>>,
    finished: bool,
) -> (Option<Sink<R>>, After<R>) {
    if !finished {
        return (Some(Sink::All { results, finish }), After::Nothing);
    }
    let results = results
        .into_iter()
        .map(|r| r.unwrap_or(Err(GroupError::Cancelled)))
        .collect();
    match finish {
        Some(finish) => (None, After::Finish(finish, results)),
        None => (None, After::Nothing),
    }
}

/// Answers for its job exactly once: with the value, or on drop with
/// [`GroupError::Panicked`] (unwinding) or [`GroupError::Cancelled`] (the
/// job was skipped or refused).
struct Answer<R> {
    shared: Arc<Shared<R>>,
    id: usize,
    sent: bool,
}

impl<R> Answer<R> {
    fn send(mut self, value: R) {
        self.sent = true;
        self.shared.deliver(self.id, Ok(value));
    }
}

impl<R> Drop for Answer<R> {
    fn drop(&mut self) {
        if !self.sent {
            let error = if std::thread::panicking() {
                GroupError::Panicked
            } else {
                GroupError::Cancelled
            };
            self.shared.deliver(self.id, Err(error));
        }
    }
}

/// A set of background jobs with one [`CancellationToken`]. See the
/// module documentation of `TaskGroup`'s home (`iron_engine_runtime::conductor` docs).
pub struct TaskGroup<R> {
    traits: Traits,
    token: CancellationToken,
    shared: Arc<Shared<R>>,
    spawned: usize,
    cancel_on_drop: bool,
}

impl<R> std::fmt::Debug for TaskGroup<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskGroup")
            .field("traits", &self.traits)
            .field("spawned", &self.spawned)
            .field("cancelled", &self.token.is_cancelled())
            .finish_non_exhaustive()
    }
}

impl<R: Send + 'static> TaskGroup<R> {
    /// An empty group whose jobs run with `traits` (executor, priority,
    /// sequence).
    pub fn new(traits: Traits) -> Self {
        Self::with_token(traits, CancellationToken::new())
    }
    /// An empty group cancelled when `parent` is (a widget's
    /// [`TaskScope`](crate::conductor::TaskScope) token, for example).
    pub fn with_parent(traits: Traits, parent: &CancellationToken) -> Self {
        Self::with_token(traits, parent.child())
    }
    fn with_token(traits: Traits, token: CancellationToken) -> Self {
        Self {
            traits,
            token: token.clone(),
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    done: VecDeque::new(),
                    outstanding: 0,
                    open: Vec::new(),
                    waker: None,
                    sink: None,
                }),
                token: token.clone(),
                failure: None,
            }),
            spawned: 0,
            cancel_on_drop: true,
        }
    }
    /// The first job whose result `is_failure` (or that panics) cancels the
    /// rest: jobs not started yet answer [`GroupError::Cancelled`] and
    /// running ones see the token. Without it, every job runs whatever the
    /// others answer. Call it before the first [`spawn`](Self::spawn); later
    /// it changes nothing.
    pub fn cancel_on_failure(
        mut self,
        is_failure: impl Fn(&R) -> bool + Send + Sync + 'static,
    ) -> Self {
        if let Some(shared) = Arc::get_mut(&mut self.shared) {
            shared.failure = Some(Box::new(is_failure));
        }
        self
    }
    /// Starts `job` on the group's executor and returns its spawn index
    /// (0, 1, 2…). The job receives the group's token: check it between
    /// steps of long work.
    ///
    /// Errors: the executor refused the job ([`SpawnError`]); it is not
    /// part of the group then.
    #[track_caller]
    pub fn spawn(
        &mut self,
        job: impl FnOnce(&CancellationToken) -> R + Send + 'static,
    ) -> Result<usize, SpawnError> {
        let id = self.spawned;
        {
            let mut st = lock(&self.shared.state);
            st.outstanding += 1;
            st.open.push(id);
        }
        let answer = Answer {
            shared: self.shared.clone(),
            id,
            sent: false,
        };
        let token = self.token.clone();
        let spawned = spawn_with_token(
            self.traits.clone(),
            self.token.clone(),
            move || answer.send(job(&token)),
            || {},
        );
        match spawned {
            Ok(_reply) => {
                self.spawned += 1;
                Ok(id)
            }
            Err(error) => {
                // The refused job already answered `Cancelled`: forget it.
                lock(&self.shared.state)
                    .done
                    .retain(|(done, _)| *done != id);
                Err(error)
            }
        }
    }
    /// Jobs spawned and not answered yet.
    pub fn pending(&self) -> usize {
        lock(&self.shared.state).outstanding
    }
    /// Spawn indexes of the jobs not answered yet, in spawn order: the ones
    /// running and the ones still waiting for a thread. After
    /// [`cancel`](Self::cancel) the waiting ones answer as the executor
    /// reaches them, so what stays here is work that has not noticed the
    /// token yet.
    pub fn running(&self) -> Vec<usize> {
        running(&self.shared)
    }
    /// Jobs spawned so far.
    pub fn len(&self) -> usize {
        self.spawned
    }
    /// True before the first [`spawn`](Self::spawn).
    pub fn is_empty(&self) -> bool {
        self.spawned == 0
    }
    /// The group's token (cancelled by [`cancel`](Self::cancel) and on drop).
    pub fn token(&self) -> &CancellationToken {
        &self.token
    }
    /// Cancels the group: jobs not started yet answer
    /// [`GroupError::Cancelled`]; running jobs see the token.
    pub fn cancel(&self) {
        self.token.cancel();
    }
    /// The next result already available, without waiting.
    pub fn try_join_next(&mut self) -> Option<GroupResult<R>> {
        lock(&self.shared.state).done.pop_front()
    }
    /// A future of the next job to finish (in completion order), or `None`
    /// once every spawned job was taken. Await it in an async context, or
    /// drive it with [`block_on`](crate::conductor::block_on) /
    /// [`TestRuntime::block_on`](crate::conductor::TestRuntime::block_on) off the UI
    /// thread.
    pub fn join_next(&mut self) -> JoinNext<'_, R> {
        JoinNext { group: self }
    }
    /// Every result in spawn order, once all jobs answered. The group stays
    /// alive until then (it is not cancelled by being consumed).
    pub fn join_all(self) -> Reply<Vec<Result<R, GroupError>>> {
        let (tx, rx) = Reply::channel();
        self.attach_all(Box::new(move |results| tx.send(results)));
        rx
    }
    /// Every result in spawn order, as a [`GroupJoin`]: wait for it with a
    /// time limit, await it, or ask which jobs still run. The jobs go on
    /// (nothing is cancelled).
    pub fn join(self) -> GroupJoin<R> {
        let shared = self.shared.clone();
        GroupJoin {
            reply: self.join_all(),
            shared,
        }
    }
    /// Cancels the group and waits for it to really stop: the answer comes
    /// once every job returned or was skipped, not when the cancellation was
    /// asked. A job that ignores the token keeps the join open;
    /// [`GroupJoin::running`] names it.
    ///
    /// ```
    /// use iron_engine_runtime::conductor::{GroupError, TaskGroup, Traits};
    /// use std::time::Duration;
    ///
    /// let mut group = TaskGroup::new(Traits::io());
    /// group.spawn(|token| {
    ///     while !token.is_cancelled() {
    ///         std::thread::yield_now();
    ///     }
    ///     "stopped"
    /// })?;
    /// let results = group
    ///     .cancel_and_join()
    ///     .wait(Duration::from_secs(10))
    ///     .map_err(|late| format!("still running: {:?}", late.running))?;
    /// // The job ran and saw the token, or was skipped before it started.
    /// assert!(matches!(results[0], Ok("stopped") | Err(GroupError::Cancelled)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn cancel_and_join(self) -> GroupJoin<R> {
        self.token.cancel();
        self.join()
    }
    /// [`join`](Self::join) that blocks the calling thread for at most
    /// `limit`. Never on the UI thread.
    ///
    /// # Errors
    ///
    /// [`GroupTimeout`] when some job did not answer in time: it lists them
    /// and carries the join, to wait again or cancel.
    pub fn join_with_deadline(
        self,
        limit: Duration,
    ) -> Result<Vec<Result<R, GroupError>>, GroupTimeout<R>> {
        self.join().wait(limit)
    }
    /// Like [`join_all`](Self::join_all), then posts `on_main(ctx, results)`
    /// to the UI thread on the [`Priority::Normal`](crate::conductor::Priority::Normal)
    /// lane, like [`spawn_with_main`](crate::conductor::spawn_with_main). The reply
    /// tells whether the post was accepted (`Err(MailboxError::Full)`: the
    /// results were dropped).
    pub fn join_all_on_main<C: ?Sized + 'static>(
        self,
        main: &MainHandle<C>,
        on_main: impl FnOnce(&mut C, Vec<Result<R, GroupError>>) + Send + 'static,
    ) -> Reply<Result<(), MailboxError>> {
        let (tx, rx) = Reply::channel();
        let main = main.clone();
        self.attach_all(Box::new(move |results| {
            tx.send(main.post(move |ctx| on_main(ctx, results)));
        }));
        rx
    }
    /// The first job to succeed; the group is then cancelled (jobs not
    /// started are skipped). When every job failed, all their errors in
    /// completion order.
    pub fn first_ok(mut self) -> Reply<Result<R, Vec<GroupError>>> {
        self.cancel_on_drop = false;
        let (tx, rx) = Reply::channel();
        let sink = Sink::First {
            errors: Vec::new(),
            tx: Some(tx),
            token: self.token.clone(),
        };
        self.attach(sink);
        rx
    }
    fn attach_all(mut self, finish: Finish<R>) {
        self.cancel_on_drop = false;
        let sink = Sink::All {
            results: (0..self.spawned).map(|_| None).collect(),
            finish: Some(finish),
        };
        self.attach(sink);
    }
    /// Feeds the results already there to `sink`, then leaves it in charge.
    fn attach(&mut self, sink: Sink<R>) {
        let mut afters = Vec::new();
        {
            let mut st = lock(&self.shared.state);
            let mut sink = Some(sink);
            let done: Vec<GroupResult<R>> = st.done.drain(..).collect();
            for (id, result) in done {
                if let Some(current) = sink.take() {
                    let (next, after) = feed(current, id, result, false);
                    sink = next;
                    afters.push(after);
                }
            }
            if st.outstanding == 0 {
                // Nothing will answer any more: close the sink now.
                let after = match sink.take() {
                    Some(Sink::All { results, finish }) => finish_all(results, finish, true).1,
                    Some(Sink::First {
                        errors,
                        tx: Some(sender),
                        ..
                    }) => After::First(sender, Err(errors)),
                    Some(Sink::First { tx: None, .. }) | None => After::Nothing,
                };
                afters.push(after);
            } else {
                st.sink = sink;
            }
        }
        for after in afters {
            after.run();
        }
    }
}

fn running<R>(shared: &Shared<R>) -> Vec<usize> {
    let mut open = lock(&shared.state).open.clone();
    open.sort_unstable();
    open
}

/// The end of a [`TaskGroup`]: every result in spawn order, once all its
/// jobs answered ([`TaskGroup::join`], [`TaskGroup::cancel_and_join`]).
/// It is a future, for async code; [`wait`](Self::wait) blocks a thread.
/// Dropping it leaves the jobs running.
pub struct GroupJoin<R> {
    reply: Reply<Vec<Result<R, GroupError>>>,
    shared: Arc<Shared<R>>,
}

impl<R> std::fmt::Debug for GroupJoin<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GroupJoin")
            .field("running", &self.running())
            .finish()
    }
}

impl<R> GroupJoin<R> {
    /// Spawn indexes of the jobs that have not answered yet.
    pub fn running(&self) -> Vec<usize> {
        running(&self.shared)
    }
    /// Asks the jobs left to stop (again, or for the first time after
    /// [`TaskGroup::join`]).
    pub fn cancel(&self) {
        self.shared.token.cancel();
    }
    /// The results when every job already answered, without waiting.
    pub fn try_take(&self) -> Option<Vec<Result<R, GroupError>>> {
        self.reply.try_take().and_then(Result::ok)
    }
    /// Blocks the calling thread for at most `limit` (counted by this
    /// thread's [`Clock`](crate::conductor::Clock)). Never on the UI thread.
    ///
    /// # Errors
    ///
    /// [`GroupTimeout`] when some job did not answer in time.
    pub fn wait(self, limit: Duration) -> Result<Vec<Result<R, GroupError>>, GroupTimeout<R>> {
        match self.reply.wait_timeout(limit) {
            Ok(results) => Ok(results),
            Err(_) => Err(GroupTimeout {
                running: self.running(),
                join: self,
            }),
        }
    }
}

impl<R> Future for GroupJoin<R> {
    type Output = Vec<Result<R, GroupError>>;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // The sender lives in the group's state until the last job answers,
        // so the reply is never dropped unanswered.
        Pin::new(&mut self.reply)
            .poll(cx)
            .map(Result::unwrap_or_default)
    }
}

/// A [`GroupJoin`] that did not end within its time limit.
pub struct GroupTimeout<R> {
    /// Spawn indexes of the jobs that had not answered when the limit
    /// passed, in spawn order.
    pub running: Vec<usize>,
    /// The join, still open: wait again, cancel, or drop it.
    pub join: GroupJoin<R>,
}

impl<R> std::fmt::Debug for GroupTimeout<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GroupTimeout")
            .field("running", &self.running)
            .finish()
    }
}

impl<R> std::fmt::Display for GroupTimeout<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} job(s) of the group still running: {:?}",
            self.running.len(),
            self.running
        )
    }
}

impl<R> std::error::Error for GroupTimeout<R> {}

impl<T: Send + 'static, E: Send + 'static> TaskGroup<Result<T, E>> {
    /// [`cancel_on_failure`](Self::cancel_on_failure) for jobs that answer a
    /// `Result`: the first `Err` (or panic) cancels the jobs left.
    pub fn cancel_on_error(self) -> Self {
        self.cancel_on_failure(Result::is_err)
    }
}

impl<R> Drop for TaskGroup<R> {
    fn drop(&mut self) {
        if self.cancel_on_drop {
            self.token.cancel();
        }
    }
}

/// Future of [`TaskGroup::join_next`].
#[must_use = "futures do nothing unless polled"]
pub struct JoinNext<'a, R> {
    group: &'a mut TaskGroup<R>,
}

impl<R> std::fmt::Debug for JoinNext<'_, R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JoinNext").finish_non_exhaustive()
    }
}

impl<R> Future for JoinNext<'_, R> {
    type Output = Option<GroupResult<R>>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut st = lock(&self.group.shared.state);
        if let Some(next) = st.done.pop_front() {
            return Poll::Ready(Some(next));
        }
        if st.outstanding == 0 {
            return Poll::Ready(None);
        }
        st.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}
