//! Cooperative cancellation with parent/child propagation.
use crate::conductor::lock;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll, Waker};

/// Child list with amortized pruning: dead entries are swept only when the list
/// doubled since the last sweep, so `child()` is O(1) amortized and the list
/// stays within twice the live children plus a small floor.
#[derive(Debug, Default)]
struct Children {
    list: Vec<Weak<Inner>>,
    prune_at: usize,
}

const PRUNE_FLOOR: usize = 16;

#[derive(Debug, Default)]
struct Inner {
    cancelled: AtomicBool,
    /// Weak, so a long-lived parent does not keep every finished child alive.
    children: Mutex<Children>,
    /// Keeps the parent node alive while this one is, so a dropped middle token
    /// still propagates cancellation to its live children.
    _parent: Option<Arc<Inner>>,
    /// Wakers of pending [`Cancelled`] futures, by key; one per live future.
    wakers: Mutex<Vec<(u64, Waker)>>,
    next_key: AtomicU64,
}

/// Future returned by [`CancellationToken::cancelled`].
#[derive(Debug)]
#[must_use = "futures do nothing unless polled"]
pub struct Cancelled {
    token: CancellationToken,
    key: Option<u64>,
}

impl Future for Cancelled {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.token.is_cancelled() {
            return Poll::Ready(());
        }
        let inner = self.token.inner.clone();
        let mut wakers = lock(&inner.wakers);
        // Re-check under the lock: `cancel` takes the wakers under it.
        if self.token.is_cancelled() {
            return Poll::Ready(());
        }
        match self.key {
            Some(key) => match wakers.iter_mut().find(|(k, _)| *k == key) {
                Some((_, waker)) => waker.clone_from(cx.waker()),
                None => wakers.push((key, cx.waker().clone())),
            },
            None => {
                let key = inner.next_key.fetch_add(1, Ordering::Relaxed);
                wakers.push((key, cx.waker().clone()));
                self.key = Some(key);
            }
        }
        Poll::Pending
    }
}

impl Drop for Cancelled {
    fn drop(&mut self) {
        if let Some(key) = self.key {
            lock(&self.token.inner.wakers).retain(|(k, _)| *k != key);
        }
    }
}

/// Handle of a timer or a listener. Dropping it (or calling
/// [`cancel`](Self::cancel)) cancels the work and removes it from its queue
/// at once, so it neither runs again nor keeps the host waking; call
/// [`detach`](Self::detach) to let a one-shot timer run unowned.
#[must_use = "dropping the handle cancels the timer; call `detach` to keep it running"]
pub struct TaskHandle {
    token: CancellationToken,
    remove: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl std::fmt::Debug for TaskHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskHandle")
            .field("cancelled", &self.token.is_cancelled())
            .finish()
    }
}

impl TaskHandle {
    pub(crate) fn new(
        token: CancellationToken,
        remove: Option<Box<dyn FnOnce() + Send + Sync>>,
    ) -> Self {
        Self { token, remove }
    }
    /// Cancels now (same as dropping the handle).
    pub fn cancel(self) {}
    /// Lets the work go on without an owner: a one-shot timer still fires, an
    /// interval keeps firing until its token (or a parent) is cancelled.
    pub fn detach(mut self) {
        self.remove = None;
    }
    /// The token of this work (cancelled with the handle).
    pub fn token(&self) -> &CancellationToken {
        &self.token
    }
    /// True once cancelled, by the handle or by a parent token.
    pub fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }
}

impl Drop for TaskHandle {
    fn drop(&mut self) {
        if let Some(remove) = self.remove.take() {
            self.token.cancel();
            remove();
        }
    }
}

/// Shared flag that tells running work to stop. Cancelling a token cancels
/// every child created from it. Cancellation is cooperative: work checks
/// [`is_cancelled`](Self::is_cancelled) between steps; blocking I/O already in
/// progress is not interrupted, its result is simply discarded.
#[derive(Debug, Clone, Default)]
pub struct CancellationToken {
    inner: Arc<Inner>,
}

impl CancellationToken {
    /// A fresh, not yet cancelled token with no parent.
    pub fn new() -> Self {
        Self::default()
    }
    /// A token cancelled when this one is (but not the other way round).
    pub fn child(&self) -> Self {
        let child = Self {
            inner: Arc::new(Inner {
                _parent: Some(self.inner.clone()),
                ..Inner::default()
            }),
        };
        if self.is_cancelled() {
            child.cancel();
        } else {
            let mut children = lock(&self.inner.children);
            if children.list.len() >= children.prune_at.max(PRUNE_FLOOR) {
                // Finished (cancelled) or dropped work: forget it.
                children.list.retain(|w| {
                    w.upgrade()
                        .is_some_and(|c| !c.cancelled.load(Ordering::Acquire))
                });
                children.prune_at = children.list.len().saturating_mul(2);
            }
            children.list.push(Arc::downgrade(&child.inner));
            drop(children);
            // Close the race with a concurrent cancel().
            if self.is_cancelled() {
                child.cancel();
            }
        }
        child
    }
    /// Cancels this token and every child created from it.
    pub fn cancel(&self) {
        if self.inner.cancelled.swap(true, Ordering::AcqRel) {
            return;
        }
        let wakers = std::mem::take(&mut *lock(&self.inner.wakers));
        for (_, waker) in wakers {
            waker.wake();
        }
        let children = std::mem::take(&mut lock(&self.inner.children).list);
        for child in children.iter().filter_map(Weak::upgrade) {
            Self { inner: child }.cancel();
        }
    }
    /// A future that completes when this token is cancelled. Lets async work
    /// (a sleep, a retry) stop at once instead of at its next check.
    pub fn cancelled(&self) -> Cancelled {
        Cancelled {
            token: self.clone(),
            key: None,
        }
    }
    /// Registered children, dead ones included until the next `child()`.
    #[cfg(test)]
    fn registered_children(&self) -> usize {
        lock(&self.inner.children).list.len()
    }
    /// True once this token or one of its ancestors was cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::Acquire)
    }
}

/// Owner of the work started on behalf of something with a lifetime, such as
/// a widget: dropping the scope cancels its token and every child token, so
/// jobs posted with [`MainHandle::post_scoped`](crate::conductor::MainHandle::post_scoped)
/// are skipped and workers checking the token stop.
#[derive(Debug, Default)]
pub struct TaskScope {
    token: CancellationToken,
}

impl TaskScope {
    /// A scope that is not cancelled yet.
    pub fn new() -> Self {
        Self::default()
    }
    /// A child token for one piece of work; cancelled with the scope.
    pub fn token(&self) -> CancellationToken {
        self.token.child()
    }
    /// Cancels everything started from this scope now.
    pub fn cancel(&self) {
        self.token.cancel();
    }
    /// True once [`cancel`](Self::cancel) was called on the scope.
    pub fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }
    /// Cancels everything started so far and starts over with a fresh
    /// token: the owner asked for something new (another query, another
    /// input) and the old work is no longer wanted.
    pub fn renew(&mut self) {
        self.token.cancel();
        self.token = CancellationToken::new();
    }
}

impl Drop for TaskScope {
    fn drop(&mut self) {
        self.token.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_a_scope_cancels_the_work_it_started() {
        let scope = TaskScope::new();
        let first = scope.token();
        let second = scope.token();
        assert!(!first.is_cancelled());
        drop(scope);
        assert!(first.is_cancelled() && second.is_cancelled());
    }
    #[test]
    fn dropped_children_do_not_accumulate_in_a_long_lived_parent() {
        let parent = CancellationToken::new();
        for _ in 0..10_000 {
            let _short_lived = parent.child();
        }
        // Dead entries are swept when the list doubles.
        assert!(
            parent.registered_children() <= 2 * PRUNE_FLOOR,
            "got {}",
            parent.registered_children()
        );
        let kept = parent.child();
        let middle = parent.child();
        let grandchild = middle.child();
        drop(middle);
        parent.cancel();
        assert!(kept.is_cancelled());
        assert!(
            grandchild.is_cancelled(),
            "a dropped middle token still propagates"
        );
    }
    #[test]
    fn cancelling_a_parent_cancels_children_only_downward() {
        let parent = CancellationToken::new();
        let child = parent.child();
        let grandchild = child.child();
        child.cancel();
        assert!(child.is_cancelled() && grandchild.is_cancelled());
        assert!(!parent.is_cancelled());
        parent.cancel();
        assert!(parent.child().is_cancelled());
    }
}
