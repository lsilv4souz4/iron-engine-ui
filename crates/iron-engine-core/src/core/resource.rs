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
//! user.load(Traits::io(), |_token| Ok("Ana".to_owned()));
//! assert!(user.is_loading());
//! // The worker answers; the UI thread applies it on its next drain.
//! while user.is_loading() {
//!     host.drain();
//!     std::thread::yield_now();
//! }
//! assert_eq!(user.state(), AsyncState::Data("Ana".to_owned()));
//! ```

use crate::core::conductor::{CancellationToken, MainHandle, TaskScope, Traits};
use crate::core::graph::{batch, Signal};
use std::cell::RefCell;

/// The value of data that loads asynchronously.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AsyncState<T, E> {
    /// No answer yet (or a new load is running).
    #[default]
    Loading,
    /// The last load answered with data.
    Data(T),
    /// The last load failed.
    Error(E),
}

impl<T, E> AsyncState<T, E> {
    /// True while waiting for an answer.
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
    /// Maps the data, keeping `Loading` and `Error`.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> AsyncState<U, E> {
        match self {
            Self::Loading => AsyncState::Loading,
            Self::Data(value) => AsyncState::Data(f(value)),
            Self::Error(error) => AsyncState::Error(error),
        }
    }
    /// Borrows the contents.
    pub fn as_ref(&self) -> AsyncState<&T, &E> {
        match self {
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

/// Data loaded on a worker for its owner (a widget, a screen).
///
/// * [`load`](Self::load) cancels the load in flight, marks the state
///   `Loading` and runs the job on the executor chosen by `traits`. The job
///   gets a [`CancellationToken`] to stop between steps.
/// * The answer is written on the UI thread (on the host's next drain) in
///   one batch: [`state`](Self::state) becomes `Data` or `Error` and
///   [`latest`](Self::latest) keeps the newest data.
/// * An answer of a load that was superseded, cancelled or whose resource
///   was dropped never arrives: the owned cancellation (`TaskScope`) drops
///   it, there is no generation number to compare.
///
/// The state is a graph signal: reading it in a computed, effect or widget
/// prop tracks it. Dropping the resource cancels its work; its signals
/// belong to the owner current at creation.
pub struct Resource<T: Send + 'static, E: Send + 'static> {
    state: Signal<AsyncState<T, E>>,
    latest: Signal<Option<T>>,
    work: RefCell<TaskScope>,
    handle: MainHandle,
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
    /// A resource in the `Loading` state that writes through `handle`, the
    /// UI thread's main handle. Its signals belong to the current owner.
    #[track_caller]
    pub fn new(handle: &MainHandle) -> Self {
        Self {
            state: Signal::new(AsyncState::Loading),
            latest: Signal::new(None),
            work: RefCell::new(TaskScope::new()),
            handle: handle.clone(),
        }
    }

    /// Starts a load, cancelling the one in flight. Returns false when the
    /// executor refused the job (its queue is full); the state then becomes
    /// `Loading` until the next load.
    pub fn load(
        &self,
        traits: Traits,
        job: impl FnOnce(&CancellationToken) -> Result<T, E> + Send + 'static,
    ) -> bool {
        let token = {
            let mut work = self.work.borrow_mut();
            work.renew();
            work.token()
        };
        self.state.set_if_changed(AsyncState::Loading);
        let state = self.state.remote_scoped(&self.handle, token.clone());
        let latest = self.latest.remote_scoped(&self.handle, token.clone());
        let work = self.work.borrow();
        work.spawn(
            traits,
            move |inner| {
                if inner.is_cancelled() || token.is_cancelled() {
                    return;
                }
                let answer = job(inner);
                if inner.is_cancelled() {
                    return;
                }
                if let Ok(value) = &answer {
                    let _ = latest.set(Some(value.clone()));
                }
                let _ = state.set(answer.into());
            },
            || {},
        )
        .is_ok()
    }

    /// Cancels the load in flight; the state stays as it is.
    pub fn cancel(&self) {
        self.work.borrow_mut().renew();
    }

    /// Sets the data directly (a cached value, an optimistic update),
    /// cancelling the load in flight.
    pub fn set(&self, value: T) {
        self.cancel();
        batch(|| {
            self.latest.set_if_changed(Some(value.clone()));
            self.state.set_if_changed(AsyncState::Data(value));
        });
    }

    /// The current state (tracked).
    pub fn state(&self) -> AsyncState<T, E> {
        self.state.try_get().unwrap_or_default()
    }

    /// True while a load is in flight or none answered yet (tracked).
    pub fn is_loading(&self) -> bool {
        self.state.with(AsyncState::is_loading)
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
}
