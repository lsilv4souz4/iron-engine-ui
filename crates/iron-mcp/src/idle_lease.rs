//! The end of a client without a session.
//!
//! A 2025 request without `Mcp-Session-Id`, and every request of the
//! 2026-07-28 version (which has no sessions), share the HTTP server's own
//! channel, and nothing tells when such a client is gone. What it turned on
//! (a frozen clock, a recording, the stress rebuild, held buttons) stayed
//! until an `end_session`, which ends every client's. Here the shared
//! channel is held while one of its requests or streams is open; once the
//! last one closes, a deadline starts, and when it passes with nothing new
//! the channel's work ends ([`end_session_of`](crate::runtime::end_session_of)).
//!
//! One thread waits on a condition variable: with a request or stream
//! open, or no deadline set, it sleeps with no timeout; a deadline wakes it
//! once. Nothing runs at rest.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[derive(Default)]
struct State {
    /// Requests and streams of the shared channel open now.
    open: usize,
    /// When the channel's work ends (set when `open` drops to 0).
    deadline: Option<Instant>,
}

/// The lease of the shared channel; see the module documentation.
pub(crate) struct IdleLease {
    idle: Duration,
    state: Mutex<State>,
    wake: Condvar,
}

/// One open request or stream of the shared channel.
pub(crate) struct Hold(Arc<IdleLease>);

impl IdleLease {
    /// A lease that ends the channel `idle` after its last request or
    /// stream closed (`Duration::ZERO`: never).
    pub(crate) fn new(idle: Duration) -> Arc<Self> {
        Arc::new(Self {
            idle,
            state: Mutex::default(),
            wake: Condvar::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Holds the channel until the returned value is dropped.
    pub(crate) fn hold(self: &Arc<Self>) -> Hold {
        let mut state = self.lock();
        state.open += 1;
        state.deadline = None;
        Hold(self.clone())
    }

    /// Waits until the channel's deadline passes and returns; never
    /// returns while a request or stream is open or none closed since.
    pub(crate) fn wait_for_expiry(&self) {
        let mut state = self.lock();
        loop {
            match state.deadline {
                Some(deadline) if state.open == 0 => {
                    let now = Instant::now();
                    if now >= deadline {
                        state.deadline = None;
                        return;
                    }
                    state = self
                        .wake
                        .wait_timeout(state, deadline - now)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
                _ => {
                    state = self
                        .wake
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            }
        }
    }

    /// No request or stream opened since the deadline last passed
    /// (nor ever).
    pub(crate) fn untouched(&self) -> bool {
        let state = self.lock();
        state.open == 0 && state.deadline.is_none()
    }

    /// Runs `end` each time the channel's deadline passes, on the calling
    /// thread, until `end` returns `false` (the app is gone).
    pub(crate) fn run(&self, mut end: impl FnMut() -> bool) {
        if self.idle.is_zero() {
            return;
        }
        loop {
            self.wait_for_expiry();
            if !end() {
                return;
            }
        }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let lease = &self.0;
        let mut state = lease.lock();
        state.open = state.open.saturating_sub(1);
        if state.open == 0 && !lease.idle.is_zero() {
            state.deadline = Some(Instant::now() + lease.idle);
            lease.wake.notify_all();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn ends(lease: &Arc<IdleLease>) -> mpsc::Receiver<Instant> {
        let (tx, rx) = mpsc::channel();
        let lease = lease.clone();
        std::thread::spawn(move || lease.run(|| tx.send(Instant::now()).is_ok()));
        rx
    }

    #[test]
    fn the_channel_ends_once_after_its_last_request_closes() {
        let lease = IdleLease::new(Duration::from_millis(60));
        let rx = ends(&lease);
        // Nothing was ever open: nothing ends.
        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err());
        let closed = {
            let _request = lease.hold();
            Instant::now()
        };
        let ended = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(ended - closed >= Duration::from_millis(60));
        // Once only: no request since.
        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err());
    }

    #[test]
    fn an_open_stream_or_a_new_request_keeps_the_channel() {
        let lease = IdleLease::new(Duration::from_millis(60));
        let rx = ends(&lease);
        let stream = lease.hold();
        drop(lease.hold());
        // A request closed but the stream is open.
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        drop(stream);
        std::thread::sleep(Duration::from_millis(30));
        // A request before the deadline starts it again.
        drop(lease.hold());
        let again = Instant::now();
        let ended = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(ended - again >= Duration::from_millis(60));
    }

    #[test]
    fn a_zero_lease_never_ends_the_channel() {
        let lease = IdleLease::new(Duration::ZERO);
        let rx = ends(&lease);
        drop(lease.hold());
        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err());
    }
}
