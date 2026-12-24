//! Bounded multi-producer queue with an explicit overflow policy.
use crate::conductor::clock::{wait_until, Clock};
use crate::conductor::lock;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::task::{Wake, Waker};
use std::time::Duration;

/// What `send` does when the mailbox is full (decision P-18).
///
/// No policy makes [`Mailbox::send`] (nor `ConductorHandle::tell`,
/// `MainHandle::post`) wait: a UI thread may call them. Only
/// [`Mailbox::send_timeout`] waits, and only under [`Overflow::Wait`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overflow {
    /// A full mailbox makes [`Mailbox::send_timeout`] wait for room, up to
    /// its timeout. [`Mailbox::send`] never waits: it refuses with
    /// [`MailboxError::Full`] exactly like `Fail`.
    Wait,
    /// Refuse the new message with [`MailboxError::Full`]. Default for
    /// commands from the user, which must not vanish silently.
    Fail,
    /// Drop the oldest queued message to make room. Suits progress and
    /// telemetry, where only the latest value matters.
    DropOldest,
    /// Drop the new message, keeping the queue intact.
    DropNewest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Why a message could not be posted to a [`Mailbox`].
#[non_exhaustive]
pub enum MailboxError {
    /// Full under [`Overflow::Fail`], or still full at the deadline.
    Full,
    /// Every receiver is gone or the mailbox was closed.
    Closed,
}

impl std::fmt::Display for MailboxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Full => write!(f, "mailbox full"),
            Self::Closed => write!(f, "mailbox closed"),
        }
    }
}
impl std::error::Error for MailboxError {}

/// Why [`Mailbox::recv_timeout`] returned no message.
///
/// Closed set: the deadline passed, or the mailbox is closed and drained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecvTimeoutError {
    /// Nothing arrived before the deadline.
    Timeout,
    /// Closed and drained: nothing will arrive.
    Closed,
}

impl std::fmt::Display for RecvTimeoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => write!(f, "no message before the deadline"),
            Self::Closed => write!(f, "mailbox closed"),
        }
    }
}
impl std::error::Error for RecvTimeoutError {}

/// What one timed receive of a conductor's worker saw.
pub(crate) enum Received<M> {
    Message(M),
    Closed,
    /// The deadline passed, [`Mailbox::kick`] was called, or the wait ended
    /// spuriously: the worker re-checks its timers.
    Woken,
}

#[derive(Debug)]
struct State<M> {
    queue: VecDeque<M>,
    closed: bool,
    dropped: u64,
    /// Messages queued so far, the largest backlog and the sends that found
    /// the mailbox full ([`Mailbox::stats`]); kept under the lock the send
    /// already holds.
    sent: u64,
    peak: usize,
    full: u64,
    /// Set by [`Mailbox::kick`]; consumed by the next timed receive.
    kicked: bool,
    /// Receivers blocked on `readable` and senders blocked on `writable`.
    /// A send or a receive signals the condvar only when someone waits.
    readers: usize,
    writers: usize,
}

#[derive(Debug)]
struct Shared<M> {
    state: Mutex<State<M>>,
    readable: Condvar,
    writable: Condvar,
    capacity: usize,
    overflow: Overflow,
    /// Messages taken with [`Mailbox::take_front`] and not yet accounted
    /// for with [`Mailbox::finish_one`] or returned: they still count in
    /// `len` and against the capacity.
    in_flight: AtomicUsize,
}

/// Counters of a [`Mailbox`] ([`Mailbox::stats`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MailboxStats {
    /// Messages waiting now (the ones a worker took and has not started
    /// count too).
    pub queued: usize,
    /// Most messages it holds.
    pub capacity: usize,
    /// What a send does when it is full.
    pub overflow: Overflow,
    /// Largest backlog seen.
    pub peak: usize,
    /// Messages queued so far.
    pub sent: u64,
    /// Sends that found it full under [`Overflow::Fail`] or
    /// [`Overflow::Wait`] (each try of a waiting send counts).
    pub full: u64,
    /// Messages discarded by [`Overflow::DropOldest`] or
    /// [`Overflow::DropNewest`].
    pub dropped: u64,
    /// No more messages are accepted.
    pub closed: bool,
    /// Senders blocked waiting for room right now.
    pub waiting_senders: usize,
}

/// Bounded queue shared by clones. Any clone may send or receive.
#[derive(Debug)]
pub struct Mailbox<M> {
    shared: Arc<Shared<M>>,
}

impl<M> Clone for Mailbox<M> {
    fn clone(&self) -> Self {
        Self {
            shared: self.shared.clone(),
        }
    }
}

/// Outcome of one attempt to queue a message.
/// Messages the attempt discarded (an evicted oldest, a dropped newest or a
/// refused one) come back so the caller drops them after unlocking: their
/// destructors may resolve replies or send to this very mailbox.
enum Push<M> {
    Done(Option<M>),
    Refused(MailboxError, M),
    /// Full under `Overflow::Wait`: the message comes back to wait.
    MustWait(M),
}

impl<M> Mailbox<M> {
    /// `capacity` is clamped to at least 1.
    pub fn bounded(capacity: usize, overflow: Overflow) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    queue: VecDeque::new(),
                    closed: false,
                    dropped: 0,
                    sent: 0,
                    peak: 0,
                    full: 0,
                    kicked: false,
                    readers: 0,
                    writers: 0,
                }),
                readable: Condvar::new(),
                writable: Condvar::new(),
                capacity: capacity.max(1),
                overflow,
                in_flight: AtomicUsize::new(0),
            }),
        }
    }
    /// Maximum number of queued messages (at least 1).
    pub fn capacity(&self) -> usize {
        self.shared.capacity
    }
    /// Number of queued messages.
    pub fn len(&self) -> usize {
        let queued = lock(&self.shared.state).queue.len();
        queued + self.shared.in_flight.load(Ordering::Acquire)
    }
    /// True when nothing is queued.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Messages discarded by `DropOldest`/`DropNewest` so far.
    pub fn dropped(&self) -> u64 {
        lock(&self.shared.state).dropped
    }
    /// Counters of this mailbox since it was created, read under one lock.
    /// ```
    /// use iron_engine_runtime::conductor::{Mailbox, Overflow};
    ///
    /// let mailbox = Mailbox::bounded(2, Overflow::Fail);
    /// let _ = (mailbox.send(1), mailbox.send(2), mailbox.send(3));
    /// let stats = mailbox.stats();
    /// assert_eq!((stats.queued, stats.peak, stats.sent, stats.full), (2, 2, 2, 1));
    /// ```
    pub fn stats(&self) -> MailboxStats {
        let state = lock(&self.shared.state);
        MailboxStats {
            queued: state.queue.len() + self.shared.in_flight.load(Ordering::Acquire),
            capacity: self.shared.capacity,
            overflow: self.shared.overflow,
            peak: state.peak,
            sent: state.sent,
            full: state.full,
            dropped: state.dropped,
            closed: state.closed,
            waiting_senders: state.writers,
        }
    }
    /// Never waits, whatever the policy: under `Wait` a full mailbox is
    /// refused with [`MailboxError::Full`] like under `Fail`.
    pub fn send(&self, message: M) -> Result<(), MailboxError> {
        let mut state = lock(&self.shared.state);
        let pushed = self.push(&mut state, message);
        let readers = state.readers;
        drop(state);
        match pushed {
            Push::Done(discarded) => {
                if readers > 0 {
                    self.shared.readable.notify_one();
                }
                drop(discarded);
                Ok(())
            }
            Push::Refused(error, _) => Err(error),
            Push::MustWait(_) => Err(MailboxError::Full),
        }
    }
    fn push(&self, state: &mut State<M>, message: M) -> Push<M> {
        if state.closed {
            return Push::Refused(MailboxError::Closed, message);
        }
        let held = state.queue.len() + self.shared.in_flight.load(Ordering::Acquire);
        if held < self.shared.capacity {
            state.queue.push_back(message);
            state.sent += 1;
            state.peak = state.peak.max(held + 1);
            return Push::Done(None);
        }
        match self.shared.overflow {
            Overflow::Fail => {
                state.full += 1;
                Push::Refused(MailboxError::Full, message)
            }
            Overflow::DropNewest => {
                // Accepted and discarded: the sender sees success.
                state.dropped += 1;
                observe_drop();
                Push::Done(Some(message))
            }
            Overflow::DropOldest => {
                let oldest = state.queue.pop_front();
                state.dropped += 1;
                observe_drop();
                state.queue.push_back(message);
                state.sent += 1;
                Push::Done(oldest)
            }
            Overflow::Wait => {
                state.full += 1;
                Push::MustWait(message)
            }
        }
    }
    /// Next message without waiting.
    pub fn try_recv(&self) -> Option<M> {
        let (message, writers) = {
            let mut state = lock(&self.shared.state);
            (state.queue.pop_front(), state.writers)
        };
        if message.is_some() && writers > 0 {
            self.shared.writable.notify_one();
        }
        message
    }
    /// Waits for a message. `None` once closed and drained.
    pub fn recv(&self) -> Option<M> {
        let mut state = lock(&self.shared.state);
        loop {
            if let Some(message) = state.queue.pop_front() {
                let writers = state.writers;
                drop(state);
                if writers > 0 {
                    self.shared.writable.notify_one();
                }
                return Some(message);
            }
            if state.closed {
                return None;
            }
            state.readers += 1;
            state = self
                .shared
                .readable
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.readers -= 1;
        }
    }
    /// Moves the `count` oldest messages (or all, if fewer) to the back of
    /// `into` under one lock. They keep counting in [`len`](Self::len) and
    /// against the capacity until the caller reports each one with
    /// [`finish_one`](Self::finish_one) or returns the rest with
    /// [`put_front`](Self::put_front). For the single consumer that drains
    /// in rounds (the main conductor).
    pub(crate) fn take_front(&self, count: usize, into: &mut VecDeque<M>) {
        let mut state = lock(&self.shared.state);
        let take = count.min(state.queue.len());
        if take == state.queue.len() && into.is_empty() {
            // Everything: swap the buffers, no message moves.
            std::mem::swap(&mut state.queue, into);
        } else {
            into.extend(state.queue.drain(..take));
        }
        self.shared.in_flight.fetch_add(take, Ordering::AcqRel);
    }
    /// One message taken with [`take_front`](Self::take_front) left the
    /// caller's batch (it runs now): room for a new one.
    pub(crate) fn finish_one(&self) {
        self.shared.in_flight.fetch_sub(1, Ordering::AcqRel);
        if self.shared.overflow == Overflow::Wait {
            let writers = lock(&self.shared.state).writers;
            if writers > 0 {
                self.shared.writable.notify_one();
            }
        }
    }
    /// Returns the messages left in `back` to the front of the queue, in
    /// order (a round that ended before its batch did).
    pub(crate) fn put_front(&self, back: &mut VecDeque<M>) {
        if back.is_empty() {
            return;
        }
        let mut state = lock(&self.shared.state);
        self.shared
            .in_flight
            .fetch_sub(back.len(), Ordering::AcqRel);
        while let Some(message) = back.pop_back() {
            state.queue.push_front(message);
        }
    }
    /// Wakes a receiver blocked in a timed receive so it re-checks its
    /// timers (a conductor's worker after a new, earlier timer). The kick is
    /// remembered until consumed, so it is never lost.
    pub(crate) fn kick(&self) {
        lock(&self.shared.state).kicked = true;
        self.shared.readable.notify_all();
    }
    /// Refuses new messages and wakes waiting receivers; queued messages can
    /// still be received.
    pub fn close(&self) {
        lock(&self.shared.state).closed = true;
        self.shared.readable.notify_all();
        self.shared.writable.notify_all();
    }
    /// Closes the mailbox and removes every queued message, returning them so
    /// the caller drops them outside the lock (their destructors may resolve
    /// replies or touch this mailbox).
    pub(crate) fn close_and_drain(&self) -> Vec<M> {
        let drained = {
            let mut state = lock(&self.shared.state);
            state.closed = true;
            state.queue.drain(..).collect()
        };
        self.shared.readable.notify_all();
        self.shared.writable.notify_all();
        drained
    }
    /// True once the mailbox was closed or every receiver is gone.
    pub fn is_closed(&self) -> bool {
        lock(&self.shared.state).closed
    }
}

/// Wakes the waiters of one mailbox when a virtual clock reaches their
/// deadline. It locks the state before notifying, so a waiter between its
/// check and its wait cannot miss the wake-up.
struct Notify<M>(Weak<Shared<M>>);
impl<M: Send + 'static> Wake for Notify<M> {
    fn wake(self: Arc<Self>) {
        if let Some(shared) = self.0.upgrade() {
            drop(lock(&shared.state));
            shared.readable.notify_all();
            shared.writable.notify_all();
        }
    }
}

impl<M: Send + 'static> Mailbox<M> {
    fn notify_waker(&self) -> Waker {
        Waker::from(Arc::new(Notify(Arc::downgrade(&self.shared))))
    }
    /// Like `send`, but under [`Overflow::Wait`] waits up to `timeout` for
    /// room (the only call of this crate that waits for room). Counts with this thread's [`Clock`] (portable, and virtual in
    /// tests); a timeout too large to represent waits without limit.
    pub fn send_timeout(&self, message: M, timeout: Duration) -> Result<(), MailboxError> {
        let clock = Clock::current();
        let deadline = clock.deadline_after(timeout);
        let waker = || self.notify_waker();
        let mut message = message;
        let mut state = lock(&self.shared.state);
        loop {
            match self.push(&mut state, message) {
                Push::Done(discarded) => {
                    let readers = state.readers;
                    drop(state);
                    if readers > 0 {
                        self.shared.readable.notify_one();
                    }
                    drop(discarded);
                    return Ok(());
                }
                Push::Refused(error, refused) => {
                    drop(state);
                    drop(refused);
                    return Err(error);
                }
                Push::MustWait(back) => {
                    message = back;
                    state.writers += 1;
                    let (mut guard, expired) =
                        wait_until(&clock, &self.shared.writable, state, deadline, &waker);
                    guard.writers -= 1;
                    if expired {
                        return Err(MailboxError::Full);
                    }
                    state = guard;
                }
            }
        }
    }
    /// Waits up to `timeout` for a message, with this thread's [`Clock`].
    /// A timeout too large to represent waits without limit.
    pub fn recv_timeout(&self, timeout: Duration) -> Result<M, RecvTimeoutError> {
        let clock = Clock::current();
        let deadline = clock.deadline_after(timeout);
        loop {
            match self.recv_until(&clock, deadline) {
                Received::Message(message) => return Ok(message),
                Received::Closed => return Err(RecvTimeoutError::Closed),
                Received::Woken => {
                    if deadline.is_some_and(|d| clock.now() >= d) {
                        return Err(RecvTimeoutError::Timeout);
                    }
                }
            }
        }
    }
    /// Like [`recv_until`](Self::recv_until), but a successful receive moves
    /// every queued message into `into` under the one lock (see
    /// [`take_front`](Self::take_front)): the caller reports each with
    /// [`finish_one`](Self::finish_one). Returns `Message(())` when `into`
    /// got at least one message.
    pub(crate) fn recv_batch_until(
        &self,
        clock: &Clock,
        deadline: Option<Duration>,
        into: &mut VecDeque<M>,
    ) -> Received<()> {
        let waker = || self.notify_waker();
        let mut state = lock(&self.shared.state);
        let mut waited = false;
        loop {
            if !state.queue.is_empty() {
                let take = state.queue.len();
                if into.is_empty() {
                    std::mem::swap(&mut state.queue, into);
                } else {
                    into.extend(state.queue.drain(..));
                }
                self.shared.in_flight.fetch_add(take, Ordering::AcqRel);
                let writers = state.writers;
                drop(state);
                if writers > 0 {
                    self.shared.writable.notify_all();
                }
                return Received::Message(());
            }
            if state.closed {
                return Received::Closed;
            }
            if std::mem::take(&mut state.kicked) || waited {
                return Received::Woken;
            }
            state.readers += 1;
            let (guard, expired) =
                wait_until(clock, &self.shared.readable, state, deadline, &waker);
            state = guard;
            state.readers -= 1;
            if expired {
                return Received::Woken;
            }
            waited = true;
        }
    }
    /// One timed receive: a message, closed, or woken (deadline reached,
    /// [`kick`](Self::kick)ed, or spuriously).
    pub(crate) fn recv_until(&self, clock: &Clock, deadline: Option<Duration>) -> Received<M> {
        let waker = || self.notify_waker();
        let mut state = lock(&self.shared.state);
        let mut waited = false;
        loop {
            if let Some(message) = state.queue.pop_front() {
                let writers = state.writers;
                drop(state);
                if writers > 0 {
                    self.shared.writable.notify_one();
                }
                return Received::Message(message);
            }
            if state.closed {
                return Received::Closed;
            }
            if std::mem::take(&mut state.kicked) || waited {
                return Received::Woken;
            }
            state.readers += 1;
            let (guard, expired) =
                wait_until(clock, &self.shared.readable, state, deadline, &waker);
            state = guard;
            state.readers -= 1;
            if expired {
                return Received::Woken;
            }
            waited = true;
        }
    }
}

/// Reports an overflow drop to `iron-observe` (rate limited there).
fn observe_drop() {
    let observer = crate::observe::global();
    if observer.is_enabled() {
        observer.issue_limited(crate::observe::Issue {
            at_ms: crate::observe::now_ms(),
            severity: crate::observe::Severity::Warn,
            area: crate::observe::Area::Queue,
            code: "mailbox_drop",
            message: "a mailbox dropped a message on overflow".to_string(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conductor::VirtualClock;

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "the blocking overflow policy waits on a condvar; wasm32 cannot block"
    )]
    fn overflow_policies_behave_as_documented() {
        let fail = Mailbox::bounded(2, Overflow::Fail);
        assert!(fail.send(1).is_ok() && fail.send(2).is_ok());
        assert_eq!(fail.send(3), Err(MailboxError::Full));

        let oldest = Mailbox::bounded(2, Overflow::DropOldest);
        for i in 1..=4 {
            assert!(oldest.send(i).is_ok());
        }
        assert_eq!((oldest.try_recv(), oldest.try_recv()), (Some(3), Some(4)));
        assert_eq!(oldest.dropped(), 2);

        let newest = Mailbox::bounded(2, Overflow::DropNewest);
        for i in 1..=4 {
            assert!(newest.send(i).is_ok());
        }
        assert_eq!((newest.try_recv(), newest.try_recv()), (Some(1), Some(2)));

        let wait = Mailbox::bounded(1, Overflow::Wait);
        assert!(wait.send(1).is_ok());
        assert_eq!(wait.send(2), Err(MailboxError::Full), "send never waits");
        assert_eq!(
            wait.send_timeout(2, Duration::from_millis(10)),
            Err(MailboxError::Full)
        );
    }

    /// A message whose destructor sends to the same mailbox (a job that
    /// owns a handle to its own queue). Dropped under the mailbox lock, it
    /// would deadlock: `std::sync::Mutex` is not reentrant.
    struct Reposts(Option<Mailbox<Reposts>>);
    impl Drop for Reposts {
        fn drop(&mut self) {
            if let Some(mailbox) = self.0.take() {
                let _ = mailbox.send(Reposts(None));
            }
        }
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn discarded_messages_are_dropped_outside_the_lock() {
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for overflow in [Overflow::DropOldest, Overflow::DropNewest, Overflow::Fail] {
                let mailbox = Mailbox::bounded(1, overflow);
                let _ = mailbox.send(Reposts(Some(mailbox.clone())));
                // Full: one message is discarded or refused, then dropped.
                let _ = mailbox.send(Reposts(Some(mailbox.clone())));
                let _ = mailbox.send_timeout(Reposts(Some(mailbox.clone())), Duration::ZERO);
                mailbox.close();
                let _ = mailbox.send(Reposts(Some(mailbox.clone())));
                while mailbox.try_recv().is_some() {}
            }
            let _ = done_tx.send(());
        });
        assert!(
            done_rx.recv_timeout(Duration::from_secs(10)).is_ok(),
            "a discarded message's destructor deadlocked on the mailbox lock"
        );
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn blocked_sender_resumes_when_a_receiver_makes_room() {
        let mailbox = Mailbox::bounded(1, Overflow::Wait);
        assert!(mailbox.send(1).is_ok());
        let receiver = mailbox.clone();
        let worker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            receiver.recv()
        });
        assert!(mailbox.send_timeout(2, Duration::from_secs(5)).is_ok());
        assert_eq!(worker.join().ok().flatten(), Some(1));
        mailbox.close();
        assert_eq!(mailbox.recv(), Some(2), "queued messages survive close");
        assert_eq!(mailbox.recv(), None);
        assert_eq!(mailbox.send(3), Err(MailboxError::Closed));
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn timed_waits_count_with_the_virtual_clock() {
        let clock = VirtualClock::new();
        let mailbox = Mailbox::<u8>::bounded(1, Overflow::Wait);
        // A receiver on another thread, under the same virtual clock.
        let (rx_clock, rx_box) = (clock.clone(), mailbox.clone());
        let receiver = std::thread::spawn(move || {
            let _guard = rx_clock.enter();
            rx_box.recv_timeout(Duration::from_secs(5))
        });
        assert!(clock.wait_for_sleepers(1, Duration::from_secs(5)));
        clock.advance(Duration::from_millis(4_999));
        assert!(!receiver.is_finished(), "not before the deadline");
        clock.advance(Duration::from_millis(1));
        assert_eq!(receiver.join().ok(), Some(Err(RecvTimeoutError::Timeout)));

        // A blocked sender times out on virtual time, not on real time.
        assert!(mailbox.send(1).is_ok());
        let (tx_clock, tx_box) = (clock.clone(), mailbox.clone());
        let sender = std::thread::spawn(move || {
            let _guard = tx_clock.enter();
            tx_box.send_timeout(2, Duration::from_secs(60))
        });
        assert!(clock.wait_for_sleepers(1, Duration::from_secs(5)));
        clock.advance(Duration::from_secs(60));
        assert_eq!(sender.join().ok(), Some(Err(MailboxError::Full)));

        // Duration::MAX waits without limit and still resolves on a message.
        let _guard = clock.enter();
        let empty = Mailbox::<u8>::bounded(1, Overflow::Fail);
        let producer = empty.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            let _ = producer.send(9);
        });
        assert_eq!(empty.recv_timeout(Duration::MAX), Ok(9));
        empty.close();
        assert_eq!(
            empty.recv_timeout(Duration::MAX),
            Err(RecvTimeoutError::Closed)
        );
        assert_eq!(
            mailbox.send_timeout(3, Duration::ZERO),
            Err(MailboxError::Full)
        );
    }

    /// (queued, peak, sent, full, dropped)
    fn counters<M>(mailbox: &Mailbox<M>) -> (usize, usize, u64, u64, u64) {
        let s = mailbox.stats();
        (s.queued, s.peak, s.sent, s.full, s.dropped)
    }

    #[test]
    fn a_mailbox_counts_what_it_queued_and_its_largest_backlog() {
        let mailbox = Mailbox::bounded(3, Overflow::Fail);
        assert_eq!(counters(&mailbox), (0, 0, 0, 0, 0));
        for n in 1..=2 {
            assert_eq!(mailbox.send(n), Ok(()));
        }
        assert_eq!(counters(&mailbox), (2, 2, 2, 0, 0));
        // The backlog shrinks; its largest size stays.
        assert_eq!((mailbox.try_recv(), mailbox.try_recv()), (Some(1), Some(2)));
        assert_eq!(mailbox.send(3), Ok(()));
        assert_eq!(counters(&mailbox), (1, 2, 3, 0, 0));
        assert_eq!(mailbox.capacity(), 3);
    }

    #[test]
    fn a_full_mailbox_counts_by_its_overflow_policy() {
        let after_five = |overflow| {
            let mailbox = Mailbox::bounded(2, overflow);
            let accepted = (1..=5).filter(|n| mailbox.send(*n).is_ok()).count();
            (accepted, counters(&mailbox))
        };
        assert_eq!(after_five(Overflow::Fail), (2, (2, 2, 2, 3, 0)));
        assert_eq!(after_five(Overflow::Wait), (2, (2, 2, 2, 3, 0)));
        // A dropped newest was never queued; the one that pushed out the
        // oldest was.
        assert_eq!(after_five(Overflow::DropNewest), (5, (2, 2, 2, 0, 3)));
        assert_eq!(after_five(Overflow::DropOldest), (5, (2, 2, 5, 0, 3)));
    }

    #[test]
    fn a_closed_mailbox_refuses_without_counting() {
        let mailbox = Mailbox::bounded(1, Overflow::DropOldest);
        assert!(!mailbox.is_closed() && mailbox.is_empty());
        assert_eq!(mailbox.send(1), Ok(()));
        mailbox.close();
        assert_eq!(mailbox.send(2), Err(MailboxError::Closed));
        assert_eq!(counters(&mailbox), (1, 1, 1, 0, 0));
        assert!(mailbox.is_closed() && mailbox.stats().closed);
        assert!(!mailbox.is_empty());
        assert_eq!(mailbox.close_and_drain(), [1]);
        assert!(mailbox.is_empty());
    }

    #[test]
    fn messages_taken_in_a_batch_hold_their_place_until_they_run() {
        let mailbox = Mailbox::bounded(3, Overflow::Fail);
        let mut batch = VecDeque::new();
        for n in 1..=3 {
            assert_eq!(mailbox.send(n), Ok(()));
        }
        mailbox.take_front(2, &mut batch);
        assert_eq!(batch, [1, 2]);
        assert_eq!(mailbox.len(), 3);
        assert_eq!(mailbox.send(4), Err(MailboxError::Full));

        // One of them runs: room for one, and the backlog is 3 again.
        assert_eq!(batch.pop_front(), Some(1));
        mailbox.finish_one();
        assert_eq!(mailbox.len(), 2);
        assert_eq!(mailbox.send(4), Ok(()));
        assert_eq!(counters(&mailbox), (3, 3, 4, 1, 0));

        // The rest goes back in front of what waits.
        mailbox.put_front(&mut batch);
        assert!(batch.is_empty());
        assert_eq!(mailbox.len(), 3);
        let order: Vec<_> = std::iter::from_fn(|| mailbox.try_recv()).collect();
        assert_eq!(order, [2, 3, 4]);
    }

    #[test]
    fn a_batch_takes_no_more_than_there_is() {
        let mailbox = Mailbox::bounded(4, Overflow::Fail);
        for n in 1..=3 {
            assert_eq!(mailbox.send(n), Ok(()));
        }
        // Added after what the batch already holds.
        let mut batch = VecDeque::from([0]);
        mailbox.take_front(9, &mut batch);
        assert_eq!(batch, [0, 1, 2, 3]);
        assert_eq!((mailbox.len(), mailbox.try_recv()), (3, None));
        for _ in 0..3 {
            mailbox.finish_one();
        }
        assert!(mailbox.is_empty());
    }
}
