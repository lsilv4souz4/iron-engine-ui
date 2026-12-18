//! Latest-value and publish channels, after Embassy's `Signal`, `Watch` and
//! `PubSub`, for any thread (`Send + Sync` when `T: Send`).
//!
//! | Type | Holds | Readers | When a reader is slow |
//! |---|---|---|---|
//! | [`SignalCell<T>`] | the latest value, taken by the reader | one | older values are overwritten |
//! | [`Watch<T>`] | the latest value, read by everyone | many, each sees every *change* it did not see yet | it skips to the latest value |
//! | [`PubSub<T>`] | the last `capacity` messages | many, each sees every message | it gets [`Lagged`]`(n)` and resumes at the oldest kept one; the publisher never blocks |
//!
//! **Not the UI `Signal<T>`.** `iron_engine_core`'s reactive/graph `Signal<T>` is a
//! UI-thread cell that re-renders the widgets reading it. These channels
//! carry values *between threads and tasks*; nothing re-renders by itself.
//! On the UI thread, hand a receiver to
//! [`MainHandle::listen`](crate::conductor::MainHandle::listen): its callback runs in
//! the drain whenever something new arrives, and may write a UI signal.
//!
//! Every type offers non-blocking `try_*` methods and `async` waits
//! (`wait`, `changed`, `recv`) that work with [`block_on`](crate::conductor::block_on),
//! [`spawn_local`](crate::conductor::spawn_local) and `MainHandle::listen`. Waiting
//! uses wakers registered under the same lock that publishes, so no wake-up
//! is lost and nothing spins. Memory is bounded: one value (or `capacity`
//! messages) plus one waker slot per live receiver.
use crate::conductor::lock;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

/// Something [`MainHandle::listen`](crate::conductor::MainHandle::listen) can follow: a
/// stream of items, `None` once it ended.
pub trait Source: Send + 'static {
    /// What each poll delivers.
    type Item: Send + 'static;
    /// Next item, or `Pending` after registering `cx`'s waker.
    fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<Self::Item>>;
}

/// Every sender is gone: no new value will come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Closed;

impl std::fmt::Display for Closed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("channel closed")
    }
}
impl std::error::Error for Closed {}

/// A subscriber fell behind: this many messages were dropped before it
/// read them. It continues with the oldest message still kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lagged(pub u64);

impl std::fmt::Display for Lagged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "lagged by {} messages", self.0)
    }
}
impl std::error::Error for Lagged {}

/// Registers `waker` for receiver `id` (one slot per receiver).
fn register(wakers: &mut Vec<(u64, Waker)>, id: u64, waker: &Waker) {
    match wakers.iter_mut().find(|(k, _)| *k == id) {
        Some((_, slot)) => slot.clone_from(waker),
        None => wakers.push((id, waker.clone())),
    }
}
fn wake_all(wakers: Vec<(u64, Waker)>) {
    for (_, waker) in wakers {
        waker.wake();
    }
}

// ---------------------------------------------------------------------------
// SignalCell

#[derive(Debug)]
struct CellState<T> {
    value: Option<T>,
    waker: Option<Waker>,
}

/// Embassy `Signal`: a single slot for the latest value. [`signal`](Self::signal)
/// overwrites whatever was not taken yet; one consumer takes it with
/// [`try_take`](Self::try_take) or `wait().await`. Suits "the newest
/// command/progress wins" between two parties. Clones share the slot.
///
/// One consumer: if two tasks wait, the last one registered is woken.
#[derive(Debug)]
pub struct SignalCell<T> {
    state: Arc<Mutex<CellState<T>>>,
}

impl<T> Clone for SignalCell<T> {
    fn clone(&self) -> Self {
        Self {
            state: self.state.clone(),
        }
    }
}

impl<T> Default for SignalCell<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> SignalCell<T> {
    /// An empty slot.
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(CellState {
                value: None,
                waker: None,
            })),
        }
    }
    /// Stores `value` (replacing an untaken one) and wakes the waiter.
    pub fn signal(&self, value: T) {
        let (old, waker) = {
            let mut state = lock(&self.state);
            (state.value.replace(value), state.waker.take())
        };
        drop(old);
        if let Some(waker) = waker {
            waker.wake();
        }
    }
    /// Takes the value, if one is there.
    pub fn try_take(&self) -> Option<T> {
        lock(&self.state).value.take()
    }
    /// True while a value waits to be taken.
    pub fn is_signaled(&self) -> bool {
        lock(&self.state).value.is_some()
    }
    /// Drops an untaken value.
    pub fn reset(&self) {
        let old = lock(&self.state).value.take();
        drop(old);
    }
    /// Takes the value, or registers `cx` to be woken by the next `signal`.
    pub fn poll_take(&self, cx: &mut Context<'_>) -> Poll<T> {
        let mut state = lock(&self.state);
        if let Some(value) = state.value.take() {
            return Poll::Ready(value);
        }
        let previous = state.waker.replace(cx.waker().clone());
        drop(state);
        // A different waiter was replaced: let it poll again (and see the
        // slot empty) instead of sleeping forever.
        if let Some(previous) = previous.filter(|w| !w.will_wake(cx.waker())) {
            previous.wake();
        }
        Poll::Pending
    }
    /// Waits for a value and takes it.
    pub async fn wait(&self) -> T {
        poll_fn(|cx| self.poll_take(cx)).await
    }
}

impl<T: Send + 'static> Source for SignalCell<T> {
    type Item = T;
    fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<T>> {
        self.poll_take(cx).map(Some)
    }
}

// ---------------------------------------------------------------------------
// Watch

#[derive(Debug)]
struct WatchState<T> {
    value: Option<T>,
    version: u64,
    senders: usize,
    wakers: Vec<(u64, Waker)>,
    next_receiver: u64,
}

/// Embassy `Watch`: the latest value, seen by many receivers. Each
/// [`WatchReceiver`] notices every change it has not seen yet (intermediate
/// values may be skipped: it always gets the latest). A new receiver
/// counts the current value as unseen, so it gets it at once.
///
/// `Watch` itself is the sending side: clones are more senders, and when the
/// last one is dropped the receivers see [`Closed`] (after the last value).
///
/// Typical use: a worker publishes progress; the UI reads the latest one in
/// its drain through [`MainHandle::listen`](crate::conductor::MainHandle::listen).
#[derive(Debug)]
pub struct Watch<T> {
    state: Arc<Mutex<WatchState<T>>>,
}

/// Receiving side of a [`Watch`]; see [`Watch::subscribe`].
#[derive(Debug)]
pub struct WatchReceiver<T> {
    state: Arc<Mutex<WatchState<T>>>,
    id: u64,
    seen: u64,
}

impl<T> Clone for Watch<T> {
    fn clone(&self) -> Self {
        lock(&self.state).senders += 1;
        Self {
            state: self.state.clone(),
        }
    }
}

impl<T> Drop for Watch<T> {
    fn drop(&mut self) {
        let wakers = {
            let mut state = lock(&self.state);
            state.senders -= 1;
            if state.senders > 0 {
                return;
            }
            std::mem::take(&mut state.wakers)
        };
        wake_all(wakers);
    }
}

impl<T> Default for Watch<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Watch<T> {
    /// No value yet.
    pub fn new() -> Self {
        Self::from_value(None)
    }
    /// Starts with `value` (version 1).
    pub fn with_value(value: T) -> Self {
        Self::from_value(Some(value))
    }
    fn from_value(value: Option<T>) -> Self {
        let version = u64::from(value.is_some());
        Self {
            state: Arc::new(Mutex::new(WatchState {
                value,
                version,
                senders: 1,
                wakers: Vec::new(),
                next_receiver: 1,
            })),
        }
    }
    /// Replaces the value and wakes every waiting receiver.
    pub fn send(&self, value: T) {
        self.send_modify(|slot| *slot = Some(value));
    }
    /// Changes the value in place (it may be `None` yet) and counts it as a
    /// change for every receiver.
    pub fn send_modify(&self, change: impl FnOnce(&mut Option<T>)) {
        let wakers = {
            let mut state = lock(&self.state);
            change(&mut state.value);
            state.version += 1;
            std::mem::take(&mut state.wakers)
        };
        wake_all(wakers);
    }
    /// A new receiver; the current value (if any) counts as unseen.
    pub fn subscribe(&self) -> WatchReceiver<T> {
        let mut state = lock(&self.state);
        let id = state.next_receiver;
        state.next_receiver += 1;
        WatchReceiver {
            state: self.state.clone(),
            id,
            seen: 0,
        }
    }
}

impl<T: Clone> Watch<T> {
    /// A copy of the latest value.
    pub fn get(&self) -> Option<T> {
        lock(&self.state).value.clone()
    }
}

impl<T> Clone for WatchReceiver<T> {
    /// Another receiver that has seen what this one has.
    fn clone(&self) -> Self {
        let mut state = lock(&self.state);
        let id = state.next_receiver;
        state.next_receiver += 1;
        Self {
            state: self.state.clone(),
            id,
            seen: self.seen,
        }
    }
}

impl<T> Drop for WatchReceiver<T> {
    fn drop(&mut self) {
        let id = self.id;
        let removed: Vec<_> = {
            let mut state = lock(&self.state);
            let (gone, kept) = std::mem::take(&mut state.wakers)
                .into_iter()
                .partition(|(k, _)| *k == id);
            state.wakers = kept;
            gone
        };
        drop(removed);
    }
}

impl<T: Clone> WatchReceiver<T> {
    /// A copy of the latest value, without marking it seen.
    pub fn get(&self) -> Option<T> {
        lock(&self.state).value.clone()
    }
    /// True when a value this receiver has not seen is there.
    pub fn has_changed(&self) -> bool {
        let state = lock(&self.state);
        state.version > self.seen && state.value.is_some()
    }
    /// The latest value if it changed since this receiver last saw one.
    pub fn try_changed(&mut self) -> Option<T> {
        let mut state = lock(&self.state);
        Self::take_change(&mut state, &mut self.seen)
    }
    fn take_change(state: &mut WatchState<T>, seen: &mut u64) -> Option<T> {
        if state.version > *seen {
            if let Some(value) = &state.value {
                *seen = state.version;
                return Some(value.clone());
            }
        }
        None
    }
    /// The next unseen value, or registers `cx`; [`Closed`] once every
    /// sender is gone and the last value was seen.
    pub fn poll_changed(&mut self, cx: &mut Context<'_>) -> Poll<Result<T, Closed>> {
        let mut state = lock(&self.state);
        if let Some(value) = Self::take_change(&mut state, &mut self.seen) {
            return Poll::Ready(Ok(value));
        }
        if state.senders == 0 {
            return Poll::Ready(Err(Closed));
        }
        register(&mut state.wakers, self.id, cx.waker());
        Poll::Pending
    }
    /// Waits for a value this receiver has not seen.
    pub async fn changed(&mut self) -> Result<T, Closed> {
        poll_fn(|cx| self.poll_changed(cx)).await
    }
}

impl<T: Clone + Send + 'static> Source for WatchReceiver<T> {
    type Item = T;
    fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<T>> {
        self.poll_changed(cx).map(Result::ok)
    }
}

// ---------------------------------------------------------------------------
// PubSub

#[derive(Debug)]
struct PubSubState<T> {
    /// `(sequence, message)`, oldest first; at most `capacity`.
    buffer: VecDeque<(u64, T)>,
    capacity: usize,
    next_seq: u64,
    senders: usize,
    subscribers: usize,
    wakers: Vec<(u64, Waker)>,
    next_subscriber: u64,
}

/// Why [`Subscriber::try_recv`] returned no message.
///
/// Closed set: nothing yet, a lag, or the end of the channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TryRecvError {
    /// Nothing new yet.
    Empty,
    /// Messages were dropped before this subscriber read them; the next
    /// call returns the oldest one still kept.
    Lagged(u64),
    /// Every publisher is gone and everything was read.
    Closed,
}

/// Why [`Subscriber::recv`] returned no message.
///
/// Closed set: a lag or the end of the channel, as a broadcast receive can only end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecvError {
    /// See [`TryRecvError::Lagged`].
    Lagged(u64),
    /// See [`TryRecvError::Closed`].
    Closed,
}

/// Embassy `PubSubChannel`: bounded broadcast. Every [`Subscriber`] sees
/// every message published after it subscribed, in order. The buffer keeps
/// the last `capacity` messages; [`publish`](Self::publish) never blocks: a
/// subscriber that fell further behind gets [`TryRecvError::Lagged`]`(n)`
/// (or [`Lagged`] through [`Source`]) and continues from the oldest message
/// still kept.
///
/// `PubSub` itself is the publishing side; clones are more publishers. When
/// the last one is dropped, subscribers read what is left, then [`Closed`].
#[derive(Debug)]
pub struct PubSub<T> {
    state: Arc<Mutex<PubSubState<T>>>,
}

/// Receiving side of a [`PubSub`]; see [`PubSub::subscribe`].
#[derive(Debug)]
pub struct Subscriber<T> {
    state: Arc<Mutex<PubSubState<T>>>,
    id: u64,
    next: u64,
}

impl<T> Clone for PubSub<T> {
    fn clone(&self) -> Self {
        lock(&self.state).senders += 1;
        Self {
            state: self.state.clone(),
        }
    }
}

impl<T> Drop for PubSub<T> {
    fn drop(&mut self) {
        let wakers = {
            let mut state = lock(&self.state);
            state.senders -= 1;
            if state.senders > 0 {
                return;
            }
            std::mem::take(&mut state.wakers)
        };
        wake_all(wakers);
    }
}

impl<T> PubSub<T> {
    /// Keeps the last `capacity` messages (at least 1).
    pub fn new(capacity: usize) -> Self {
        Self {
            state: Arc::new(Mutex::new(PubSubState {
                buffer: VecDeque::new(),
                capacity: capacity.max(1),
                next_seq: 0,
                senders: 1,
                subscribers: 0,
                wakers: Vec::new(),
                next_subscriber: 1,
            })),
        }
    }
    /// Delivers `message` to every subscriber and returns how many there
    /// are. With none, the message is dropped (a later subscriber only sees
    /// later messages). Never blocks.
    pub fn publish(&self, message: T) -> usize {
        let (subscribers, evicted, wakers) = {
            let mut state = lock(&self.state);
            if state.subscribers == 0 {
                return 0;
            }
            let seq = state.next_seq;
            state.next_seq += 1;
            state.buffer.push_back((seq, message));
            let evicted = if state.buffer.len() > state.capacity {
                state.buffer.pop_front()
            } else {
                None
            };
            (
                state.subscribers,
                evicted,
                std::mem::take(&mut state.wakers),
            )
        };
        drop(evicted);
        wake_all(wakers);
        subscribers
    }
    /// A subscriber that receives the messages published from now on.
    pub fn subscribe(&self) -> Subscriber<T> {
        let mut state = lock(&self.state);
        state.subscribers += 1;
        let id = state.next_subscriber;
        state.next_subscriber += 1;
        Subscriber {
            state: self.state.clone(),
            id,
            next: state.next_seq,
        }
    }
    /// Live subscribers.
    pub fn subscribers(&self) -> usize {
        lock(&self.state).subscribers
    }
}

impl<T> Clone for Subscriber<T> {
    /// Another subscriber at the same position.
    fn clone(&self) -> Self {
        let mut state = lock(&self.state);
        state.subscribers += 1;
        let id = state.next_subscriber;
        state.next_subscriber += 1;
        Self {
            state: self.state.clone(),
            id,
            next: self.next,
        }
    }
}

impl<T> Drop for Subscriber<T> {
    fn drop(&mut self) {
        let id = self.id;
        let removed: Vec<_> = {
            let mut state = lock(&self.state);
            state.subscribers -= 1;
            let (gone, kept) = std::mem::take(&mut state.wakers)
                .into_iter()
                .partition(|(k, _)| *k == id);
            state.wakers = kept;
            gone
        };
        drop(removed);
    }
}

impl<T: Clone> Subscriber<T> {
    fn next_in(state: &PubSubState<T>, next: &mut u64) -> Result<T, TryRecvError> {
        let oldest = state.buffer.front().map_or(state.next_seq, |(seq, _)| *seq);
        if *next < oldest {
            let lagged = oldest - *next;
            *next = oldest;
            return Err(TryRecvError::Lagged(lagged));
        }
        let index = usize::try_from(*next - oldest).unwrap_or(usize::MAX);
        if let Some((_, message)) = state.buffer.get(index) {
            *next += 1;
            return Ok(message.clone());
        }
        if state.senders == 0 {
            return Err(TryRecvError::Closed);
        }
        Err(TryRecvError::Empty)
    }
    /// The next message without waiting.
    pub fn try_recv(&mut self) -> Result<T, TryRecvError> {
        let state = lock(&self.state);
        Self::next_in(&state, &mut self.next)
    }
    /// The next message, a lag report, or registers `cx`.
    pub fn poll_recv(&mut self, cx: &mut Context<'_>) -> Poll<Result<T, RecvError>> {
        let mut state = lock(&self.state);
        match Self::next_in(&state, &mut self.next) {
            Ok(message) => Poll::Ready(Ok(message)),
            Err(TryRecvError::Lagged(n)) => Poll::Ready(Err(RecvError::Lagged(n))),
            Err(TryRecvError::Closed) => Poll::Ready(Err(RecvError::Closed)),
            Err(TryRecvError::Empty) => {
                register(&mut state.wakers, self.id, cx.waker());
                Poll::Pending
            }
        }
    }
    /// Waits for the next message (or a lag report).
    pub async fn recv(&mut self) -> Result<T, RecvError> {
        poll_fn(|cx| self.poll_recv(cx)).await
    }
}

impl<T: Clone + Send + 'static> Source for Subscriber<T> {
    type Item = Result<T, Lagged>;
    fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.poll_recv(cx).map(|result| match result {
            Ok(message) => Some(Ok(message)),
            Err(RecvError::Lagged(n)) => Some(Err(Lagged(n))),
            Err(RecvError::Closed) => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn signal_cell_keeps_only_the_latest_and_wakes_the_waiter() {
        let cell = SignalCell::new();
        assert_eq!(cell.try_take(), None);
        cell.signal(1);
        cell.signal(2);
        assert!(cell.is_signaled());
        assert_eq!(cell.try_take(), Some(2), "the older value was overwritten");
        assert_eq!(cell.try_take(), None);
        let producer = cell.clone();
        let worker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            producer.signal(3);
        });
        assert_eq!(crate::conductor::block_on(cell.wait()), 3);
        let _ = worker.join();
        cell.signal(4);
        cell.reset();
        assert!(!cell.is_signaled());
    }

    #[test]
    fn watch_gives_every_receiver_the_latest_change() {
        let watch = Watch::new();
        let mut a = watch.subscribe();
        assert_eq!(a.try_changed(), None, "no value yet");
        watch.send(1);
        let mut b = watch.subscribe();
        watch.send(2);
        watch.send(3);
        assert_eq!(a.try_changed(), Some(3), "intermediate values are skipped");
        assert_eq!(a.try_changed(), None, "seen");
        assert_eq!(b.try_changed(), Some(3));
        let mut late = watch.subscribe();
        assert!(late.has_changed(), "a new receiver gets the current value");
        assert_eq!(late.try_changed(), Some(3));
        let mut copy = late.clone();
        assert_eq!(copy.try_changed(), None, "a clone has seen what it saw");
        watch.send_modify(|v| *v = v.map(|n| n * 10));
        assert_eq!(copy.get(), Some(30));
        assert_eq!(watch.get(), Some(30));
        drop(watch);
        assert_eq!(
            crate::conductor::block_on(a.changed()),
            Ok(30),
            "last value first"
        );
        assert_eq!(crate::conductor::block_on(a.changed()), Err(Closed));
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn watch_wakes_a_receiver_on_another_thread_without_losing_wakeups() {
        let watch = Watch::new();
        let mut rx = watch.subscribe();
        let worker = std::thread::spawn(move || {
            let mut seen = Vec::new();
            while let Ok(v) = crate::conductor::block_on(rx.changed()) {
                seen.push(v);
            }
            seen
        });
        for i in 1..=1000 {
            watch.send(i);
        }
        drop(watch);
        let seen = worker.join().unwrap_or_default();
        assert_eq!(seen.last(), Some(&1000), "the final value always arrives");
        assert!(seen.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn pubsub_delivers_to_all_and_reports_a_lagging_subscriber() {
        let bus = PubSub::new(3);
        assert_eq!(bus.publish(0), 0, "no subscriber, nothing kept");
        let mut fast = bus.subscribe();
        let mut slow = bus.subscribe();
        for i in 1..=2 {
            assert_eq!(bus.publish(i), 2);
            assert_eq!(fast.try_recv(), Ok(i));
        }
        for i in 3..=6 {
            bus.publish(i);
            assert_eq!(fast.try_recv(), Ok(i));
        }
        assert_eq!(fast.try_recv(), Err(TryRecvError::Empty));
        // `slow` read nothing; only 4, 5, 6 are kept.
        assert_eq!(slow.try_recv(), Err(TryRecvError::Lagged(3)));
        assert_eq!(slow.try_recv(), Ok(4));
        let mut copy = slow.clone();
        assert_eq!((slow.try_recv(), copy.try_recv()), (Ok(5), Ok(5)));
        assert_eq!(bus.subscribers(), 3);
        drop(copy);
        let publisher = bus.clone();
        drop(bus);
        let worker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            publisher.publish(7);
        });
        assert_eq!(crate::conductor::block_on(fast.recv()), Ok(7));
        let _ = worker.join();
        assert_eq!(slow.try_recv(), Ok(6));
        assert_eq!(slow.try_recv(), Ok(7));
        assert_eq!(slow.try_recv(), Err(TryRecvError::Closed));
        assert_eq!(
            crate::conductor::block_on(fast.recv()),
            Err(RecvError::Closed)
        );
    }

    #[test]
    fn channels_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<SignalCell<u8>>();
        assert_send_sync::<Watch<u8>>();
        assert_send_sync::<WatchReceiver<u8>>();
        assert_send_sync::<PubSub<u8>>();
        assert_send_sync::<Subscriber<u8>>();
    }
}
