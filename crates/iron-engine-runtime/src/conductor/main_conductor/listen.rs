//! Listeners: sources that wake the UI and deliver items in the drain.
use super::*;

impl<C: ?Sized + 'static> MainHandle<C> {
    /// Follows `source` (a [`WatchReceiver`](crate::conductor::sync::WatchReceiver), a
    /// [`Subscriber`](crate::conductor::sync::Subscriber), a
    /// [`SignalCell`](crate::conductor::sync::SignalCell)...) on the UI thread: whenever
    /// it has something new, from any thread, the host is woken and
    /// `on_item` runs in the next drain with the context. The listener is
    /// polled once at the start, so a value already there is delivered.
    /// Ends when the source ends or the handle is dropped.
    pub fn listen<S: Source>(
        &self,
        source: S,
        on_item: impl FnMut(&mut C, S::Item) + Send + 'static,
    ) -> TaskHandle {
        let token = CancellationToken::new();
        if self.shared.is_closed() {
            token.cancel();
            return TaskHandle::new(token, None);
        }
        let listener: Arc<Listener<C, S, _>> = Arc::new(Listener {
            queued: AtomicBool::new(false),
            token: token.clone(),
            shared: Arc::downgrade(&self.shared),
            slot: Mutex::new(Some((source, on_item))),
        });
        let weak = Arc::downgrade(&listener);
        Waker::from(listener).wake();
        TaskHandle::new(
            token,
            Some(Box::new(move || {
                if let Some(listener) = weak.upgrade() {
                    let taken = lock(&listener.slot).take();
                    drop(taken);
                }
            })),
        )
    }
}

/// State of one [`MainHandle::listen`]. It is its own waker: waking it
/// queues it (once) for the next drain.
struct Listener<C: ?Sized, S, F> {
    queued: AtomicBool,
    token: CancellationToken,
    shared: Weak<Shared<C>>,
    slot: Mutex<Option<(S, F)>>,
}

impl<C, S, F> Wake for Listener<C, S, F>
where
    C: ?Sized + 'static,
    S: Source,
    F: FnMut(&mut C, S::Item) + Send + 'static,
{
    fn wake(self: Arc<Self>) {
        if self.queued.swap(true, Ordering::AcqRel) {
            return;
        }
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        lock(&shared.ready).push_back(self);
        if !shared.draining.load(Ordering::SeqCst) {
            MainHandle { shared }.wake();
        }
    }
}

impl<C, S, F> Ready<C> for Listener<C, S, F>
where
    C: ?Sized + 'static,
    S: Source,
    F: FnMut(&mut C, S::Item) + Send + 'static,
{
    fn run(self: Arc<Self>, ctx: &mut C) {
        // Before polling: a wake during the poll queues it again.
        self.queued.store(false, Ordering::Release);
        let taken = lock(&self.slot).take();
        let Some((mut source, mut on_item)) = taken else {
            return;
        };
        if self.token.is_cancelled() {
            return;
        }
        let waker = Waker::from(self.clone());
        let mut cx = Context::from_waker(&waker);
        let mut ended = false;
        for delivered in 0.. {
            if delivered == MAX_ITEMS_PER_LISTENER_RUN {
                // More may be waiting: continue in a later round.
                waker.wake_by_ref();
                break;
            }
            match source.poll_next(&mut cx) {
                Poll::Ready(Some(item)) => on_item(ctx, item),
                Poll::Ready(None) => {
                    ended = true;
                    break;
                }
                Poll::Pending => break,
            }
            if self.token.is_cancelled() {
                break;
            }
        }
        if !ended {
            // Checked under the slot lock: a cancel from another thread
            // (`TaskHandle` drop) cancels first and then takes the slot under
            // the same lock, so the pair is never put back after it.
            // Otherwise the source's waker would keep this listener (and the
            // closure) alive until the source wakes again, or forever.
            let mut slot = lock(&self.slot);
            if self.token.is_cancelled() {
                drop(slot);
                drop((source, on_item));
            } else {
                *slot = Some((source, on_item));
            }
        }
    }
}

/// A job the UI thread keeps and runs in its next drain each time it is
/// [requested](Coalesced::request), from any thread. Made by
/// [`MainHandle::coalesced`].
///
/// Requests between two drains count as one, and a request is never refused
/// for lack of room: the job is queued by itself at most once, outside the
/// bounded lanes. It is the way to hand the UI the newest state of something
/// (the answer of a load, the pending writes of a signal) without depending
/// on a free place in the queue. A request allocates nothing.
pub struct Coalesced<C: ?Sized> {
    job: Arc<CoalescedJob<C>>,
}

impl<C: ?Sized> Clone for Coalesced<C> {
    fn clone(&self) -> Self {
        Self {
            job: self.job.clone(),
        }
    }
}

impl<C: ?Sized> std::fmt::Debug for Coalesced<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Coalesced")
            .field("requested", &self.job.queued.load(Ordering::Acquire))
            .finish()
    }
}

type CoalescedFn<C> = Box<dyn FnMut(&mut C) + Send>;

struct CoalescedJob<C: ?Sized> {
    queued: AtomicBool,
    shared: Weak<Shared<C>>,
    job: Mutex<CoalescedFn<C>>,
}

impl<C: ?Sized + 'static> Ready<C> for CoalescedJob<C> {
    fn run(self: Arc<Self>, ctx: &mut C) {
        // Before running: a request made by the job itself, or from another
        // thread while it runs, queues it again.
        self.queued.store(false, Ordering::Release);
        (lock(&self.job))(ctx);
    }
}

impl<C: ?Sized + 'static> Coalesced<C> {
    /// Asks for one run of the job in the next drain. False when the UI
    /// conductor is gone or closed (the job will not run).
    pub fn request(&self) -> bool {
        let Some(shared) = self.job.shared.upgrade() else {
            return false;
        };
        if shared.is_closed() {
            return false;
        }
        if !self.job.queued.swap(true, Ordering::AcqRel) {
            lock(&shared.ready).push_back(self.job.clone());
            if !shared.draining.load(Ordering::SeqCst) {
                MainHandle { shared }.wake();
            }
        }
        true
    }
    /// True while a request waits for the next drain.
    pub fn is_requested(&self) -> bool {
        self.job.queued.load(Ordering::Acquire)
    }
}

impl<C: ?Sized + 'static> MainHandle<C> {
    /// A job that runs on the UI thread, once per drain, whenever it was
    /// [requested](Coalesced::request) since the previous run.
    ///
    /// ```
    /// use iron_engine_runtime::conductor::{DrainBudget, MainConductor};
    /// use std::sync::atomic::{AtomicU32, Ordering};
    /// use std::sync::Arc;
    ///
    /// // One place in each lane, and it is taken.
    /// let main: MainConductor<u32> = MainConductor::new(1);
    /// let handle = main.handle();
    /// handle.post(|_| {})?;
    /// assert!(handle.post(|_| {}).is_err());
    ///
    /// let newest = Arc::new(AtomicU32::new(0));
    /// let read = newest.clone();
    /// let show = handle.coalesced(move |shown: &mut u32| *shown = read.load(Ordering::Acquire));
    /// for value in 1..=1000 {
    ///     newest.store(value, Ordering::Release);
    ///     assert!(show.request(), "never refused for lack of room");
    /// }
    /// let mut shown = 0;
    /// let report = main.drain(&mut shown, DrainBudget::default());
    /// assert_eq!((shown, report.ran), (1000, 2), "one run for a thousand requests");
    /// # Ok::<(), iron_engine_runtime::conductor::MailboxError>(())
    /// ```
    pub fn coalesced(&self, job: impl FnMut(&mut C) + Send + 'static) -> Coalesced<C> {
        Coalesced {
            job: Arc::new(CoalescedJob {
                queued: AtomicBool::new(false),
                shared: Arc::downgrade(&self.shared),
                job: Mutex::new(Box::new(job)),
            }),
        }
    }
}
