//! Parked workers: each slot has a "sleeping" flag and the
//! `Thread` of its worker. Whoever has work wakes one without taking the lock of the
//! pool: it flips the flag of a sleeping one and calls `unpark`.
use super::*;
use std::sync::atomic::AtomicU8;
use std::thread::Thread;

/// One flag and one thread handle per worker slot.
pub(super) struct Sleepers {
    slots: Vec<Sleeper>,
    /// Flags set: lets a waker skip the scan when nobody sleeps.
    pub(super) asleep: AtomicUsize,
    /// Workers woken to look for work that have not found any yet
    /// (Tokio's "searching" workers). While one looks, a new job wakes
    /// nobody else; the one that finds work wakes the next if more waits.
    pub(super) searching: AtomicUsize,
}

struct Sleeper {
    /// [`AWAKE`], [`ASLEEP`] or [`SEARCHER`]. Waking and marking a worker
    /// as a searcher is one atomic step, so a plain wake racing a
    /// `notify` can never hand the searcher mark to the wrong worker.
    state: AtomicU8,
    thread: Mutex<Option<Thread>>,
}

const AWAKE: u8 = 0;
const ASLEEP: u8 = 1;
/// Woken by [`Sleepers::notify`]: counted in `searching`.
const SEARCHER: u8 = 2;

impl Sleepers {
    pub(super) fn new(slots: usize) -> Self {
        Self {
            slots: (0..slots)
                .map(|_| Sleeper {
                    state: AtomicU8::new(AWAKE),
                    thread: Mutex::new(None),
                })
                .collect(),
            asleep: AtomicUsize::new(0),
            searching: AtomicUsize::new(0),
        }
    }

    /// The current thread serves `slot` (called when a worker starts).
    pub(super) fn register(&self, slot: usize) {
        if let Some(s) = self.slots.get(slot) {
            s.state.store(AWAKE, Ordering::SeqCst);
            *lock(&s.thread) = Some(std::thread::current());
        }
    }

    /// Announces that `slot` is about to park. Called with the state lock
    /// held, so a submission that takes the lock later sees it; a deque push
    /// (no lock) either sees it or is seen by the caller's re-check.
    pub(super) fn prepare(&self, slot: usize) {
        if let Some(s) = self.slots.get(slot) {
            s.state.store(ASLEEP, Ordering::SeqCst);
            self.asleep.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Withdraws the announcement; false if a waker already took it.
    pub(super) fn cancel(&self, slot: usize) -> bool {
        self.slots.get(slot).is_some_and(|s| self.take(s, AWAKE))
    }

    /// Parks until a waker clears the flag (spurious returns park again).
    pub(super) fn park(&self, slot: usize) {
        if let Some(s) = self.slots.get(slot) {
            while s.state.load(Ordering::SeqCst) == ASLEEP {
                std::thread::park();
            }
        }
    }

    /// Wakes every sleeping worker.
    pub(super) fn wake_all(&self) {
        for s in &self.slots {
            self.wake(s, AWAKE);
        }
    }

    /// Flips a sleeping slot to `to` (awake or searcher); false if it was
    /// not asleep.
    fn take(&self, s: &Sleeper, to: u8) -> bool {
        let taken = s
            .state
            .compare_exchange(ASLEEP, to, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok();
        if taken {
            self.asleep.fetch_sub(1, Ordering::SeqCst);
        }
        taken
    }

    fn wake(&self, s: &Sleeper, to: u8) -> bool {
        if !self.take(s, to) {
            return false;
        }
        if let Some(thread) = lock(&s.thread).as_ref() {
            thread.unpark();
        }
        true
    }
}

impl Sleepers {
    /// A job is waiting: wakes one parked worker as a searcher, unless one
    /// already searches (it will find this job or wake the next). False
    /// when nobody searches and nobody sleeps (the caller may start a
    /// worker).
    pub(super) fn notify(&self) -> bool {
        if self
            .searching
            .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return true;
        }
        let woken = self.asleep.load(Ordering::SeqCst) > 0
            && self.slots.iter().any(|s| self.wake(s, SEARCHER));
        if !woken {
            self.searching.fetch_sub(1, Ordering::SeqCst);
        }
        woken
    }

    /// Whether `slot` was woken as a searcher (clears the mark).
    pub(super) fn woke_as_searcher(&self, slot: usize) -> bool {
        self.slots
            .get(slot)
            .is_some_and(|s| s.state.swap(AWAKE, Ordering::SeqCst) == SEARCHER)
    }

    /// A searcher stops searching; true if it was the last one.
    pub(super) fn stop_searching(&self) -> bool {
        self.searching.fetch_sub(1, Ordering::SeqCst) == 1
    }
}

impl Sleepers {
    /// Wakes one sleeping worker whether or not one searches (submissions
    /// from outside the pool: the latency of one job matters more there
    /// than the cost of a spare wake).
    pub(super) fn wake_one(&self) -> bool {
        if self.asleep.load(Ordering::SeqCst) == 0 {
            return false;
        }
        self.slots.iter().any(|s| self.wake(s, AWAKE))
    }
}
