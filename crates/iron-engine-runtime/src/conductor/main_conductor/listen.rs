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
