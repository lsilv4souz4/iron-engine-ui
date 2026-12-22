//! The idle moment of the host: no input and no animation, with a frame
//! already on screen. Widgets that left work for later wait for it here; the
//! host tells it here. Per UI thread.
//!
//! A widget calls [`wake_when_idle`] with its host wake and compares
//! [`idle_count`] in its `tick`. The host calls [`host_reports_idle`] once
//! and [`note_idle`] at each idle moment somebody waits for. Without a host
//! that reports ([`is_reported`] is `false`: a test, a headless run) nobody
//! will ever tell, so the widget goes on at once.
//!
//! ```
//! use iron_engine_core::core::idle;
//! use std::sync::Arc;
//!
//! let before = idle::idle_count();
//! idle::wake_when_idle(Arc::new(|| {}));
//! assert!(idle::has_waiters());
//! assert_eq!(idle::note_idle(), 1);
//! assert_eq!(idle::idle_count(), before + 1);
//! assert!(!idle::has_waiters());
//! ```

use std::cell::{Cell, RefCell};
use std::sync::Arc;

/// Asks the host for a frame.
type Wake = Arc<dyn Fn() + Send + Sync>;

iron_thread_store::thread_store! {
    static REPORTED: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
    static WAITERS: RefCell<Vec<Wake>> = const { RefCell::new(Vec::new()) };
}

/// The host of this thread tells its idle moments (called by the host).
pub fn host_reports_idle() {
    REPORTED.with(|r| r.set(true));
}

/// A host on this thread tells its idle moments.
pub fn is_reported() -> bool {
    REPORTED.with(Cell::get)
}

/// How many idle moments the host has told on this thread.
pub fn idle_count() -> u64 {
    COUNT.with(Cell::get)
}

/// Calls `wake` at the next idle moment (once).
pub fn wake_when_idle(wake: Wake) {
    WAITERS.with(|w| w.borrow_mut().push(wake));
}

/// Somebody waits for the next idle moment.
pub fn has_waiters() -> bool {
    WAITERS.with(|w| !w.borrow().is_empty())
}

/// The host is idle: counts the moment and wakes whoever waited. Returns how
/// many were woken.
pub fn note_idle() -> usize {
    COUNT.with(|c| c.set(c.get().wrapping_add(1)));
    // Taken first: a wake may register another wait.
    let waiters = WAITERS.with(|w| std::mem::take(&mut *w.borrow_mut()));
    for wake in &waiters {
        wake();
    }
    waiters.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn each_waiter_is_woken_once() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let before = idle_count();
        wake_when_idle(Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        assert!(has_waiters());
        assert_eq!(note_idle(), 1);
        assert_eq!(note_idle(), 0, "nobody waits any more");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(idle_count(), before + 2);
    }

    #[test]
    fn no_host_reports_until_one_says_so() {
        // Each test runs on its own thread.
        assert!(!is_reported());
        host_reports_idle();
        assert!(is_reported());
    }
}
