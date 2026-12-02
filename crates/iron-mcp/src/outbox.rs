//! The bounded queue between the server (UI thread) and the thread
//! of a transport that pushes notifications to a client (an SSE stream on
//! HTTP, the open `subscriptions/listen` on stdio).
//!
//! The UI thread never blocks on a client: it pushes and returns. Memory is
//! bounded however slow the client reads:
//!
//! * a notification with a key (the resource URI of
//!   `notifications/resources/updated`) is not queued twice: while one for
//!   that URI waits, the next is the same message and is dropped, so a client
//!   that does not read holds at most one message per resource it watches;
//! * past [`MAX_ITEMS`] messages or [`MAX_BYTES`] bytes the queue is
//!   emptied and closed: the client lost messages, so its stream ends (it
//!   may listen again) instead of growing without limit.
//!
//! The transport thread waits on a condition variable (no polling) for a
//! message, the close, or its own keep-alive timeout.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Most messages queued for one client.
pub(crate) const MAX_ITEMS: usize = 256;
/// Most bytes queued for one client.
pub(crate) const MAX_BYTES: usize = 1 << 20;

#[derive(Default)]
struct State {
    items: VecDeque<(Option<String>, String)>,
    bytes: usize,
    /// No more messages are accepted (the stream ends after what is queued).
    closed: bool,
    /// The queue overflowed: what it held was dropped.
    overflowed: bool,
}

/// What [`Outbox::next`] found.
// The transports that read an outbox are native only.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// A message to send.
    Message(String),
    /// Nothing arrived within the wait.
    Idle,
    /// The queue is closed and empty: the stream ends.
    Closed,
}

/// A bounded, coalescing queue of JSON-RPC messages for one client.
#[derive(Default)]
pub(crate) struct Outbox {
    state: Mutex<State>,
    ready: Condvar,
}

impl std::fmt::Debug for Outbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Outbox")
            .field("len", &self.len())
            .field("closed", &self.is_closed())
            .finish()
    }
}

impl Outbox {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues `text`. A message with a `key` already waiting is not queued
    /// again. `false` when the queue is closed (or closes now because it
    /// overflowed): the client is gone or lost messages.
    pub(crate) fn push(&self, key: Option<&str>, text: String) -> bool {
        let mut state = self.lock();
        if state.closed {
            return false;
        }
        if let Some(key) = key {
            if state.items.iter().any(|(k, _)| k.as_deref() == Some(key)) {
                return true;
            }
        }
        if state.items.len() >= MAX_ITEMS || state.bytes + text.len() > MAX_BYTES {
            state.items.clear();
            state.bytes = 0;
            state.closed = true;
            state.overflowed = true;
            self.ready.notify_all();
            return false;
        }
        state.bytes += text.len();
        state.items.push_back((key.map(str::to_owned), text));
        self.ready.notify_all();
        true
    }

    /// Queues a last message past the limits, then closes: the stream ends
    /// once the client has it (the server's final answer).
    pub(crate) fn finish(&self, last: Option<String>) {
        let mut state = self.lock();
        if !state.closed {
            if let Some(text) = last {
                state.bytes += text.len();
                state.items.push_back((None, text));
            }
            state.closed = true;
        }
        self.ready.notify_all();
    }

    /// Closes and drops what is queued (the client left).
    pub(crate) fn abandon(&self) {
        let mut state = self.lock();
        state.items.clear();
        state.bytes = 0;
        state.closed = true;
        self.ready.notify_all();
    }

    /// `true` once nothing more is accepted.
    pub(crate) fn is_closed(&self) -> bool {
        self.lock().closed
    }

    /// `true` when the queue was emptied because it overflowed.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn overflowed(&self) -> bool {
        self.lock().overflowed
    }

    /// Messages waiting.
    pub(crate) fn len(&self) -> usize {
        self.lock().items.len()
    }

    /// The next message, waiting at most `wait` for one.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn next(&self, wait: Duration) -> Next {
        let mut state = self.lock();
        if state.items.is_empty() && !state.closed {
            state = self
                .ready
                .wait_timeout_while(state, wait, |s| s.items.is_empty() && !s.closed)
                .map(|(guard, _)| guard)
                .unwrap_or_else(|e| e.into_inner().0);
        }
        match state.items.pop_front() {
            Some((_, text)) => {
                state.bytes = state.bytes.saturating_sub(text.len());
                Next::Message(text)
            }
            None if state.closed => Next::Closed,
            None => Next::Idle,
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// A client that never reads holds one message per watched resource,
    /// however many updates come.
    #[test]
    fn updates_of_one_resource_are_not_queued_twice() {
        let outbox = Outbox::default();
        for i in 0..100_000 {
            let uri = ["iron://ui/theme", "iron://ui/page", "iron://ui/telemetry"][i % 3];
            assert!(outbox.push(Some(uri), format!("{{\"uri\":\"{uri}\"}}")));
        }
        assert_eq!(outbox.len(), 3);
        assert!(!outbox.is_closed());
    }

    /// Messages without a key (or many keys) stop at the limit: the queue is
    /// emptied and closed instead of growing.
    #[test]
    fn an_overflowing_queue_is_emptied_and_closed() {
        let outbox = Outbox::default();
        let mut accepted = 0;
        for i in 0..10_000 {
            if !outbox.push(Some(&format!("k{i}")), "x".repeat(100)) {
                break;
            }
            accepted += 1;
        }
        assert_eq!(accepted, MAX_ITEMS);
        assert!(outbox.is_closed() && outbox.overflowed());
        assert_eq!(outbox.len(), 0);
        assert_eq!(outbox.next(Duration::ZERO), Next::Closed);
        let big = Outbox::default();
        assert!(!big.push(None, "y".repeat(MAX_BYTES + 1)));
        assert!(big.overflowed());
    }

    #[test]
    fn finish_delivers_the_last_message_then_closes() {
        let outbox = Outbox::default();
        assert!(outbox.push(None, "a".into()));
        outbox.finish(Some("end".into()));
        assert!(!outbox.push(None, "late".into()));
        assert_eq!(outbox.next(Duration::ZERO), Next::Message("a".into()));
        assert_eq!(outbox.next(Duration::ZERO), Next::Message("end".into()));
        assert_eq!(outbox.next(Duration::ZERO), Next::Closed);
    }

    #[test]
    fn a_waiting_reader_wakes_on_a_message_and_on_close() {
        let outbox = std::sync::Arc::new(Outbox::default());
        let reader = {
            let outbox = outbox.clone();
            std::thread::spawn(move || {
                let first = outbox.next(Duration::from_secs(10));
                let second = outbox.next(Duration::from_secs(10));
                (first, second)
            })
        };
        std::thread::sleep(Duration::from_millis(20));
        assert!(outbox.push(None, "m".into()));
        std::thread::sleep(Duration::from_millis(20));
        outbox.abandon();
        let (first, second) = reader.join().unwrap_or((Next::Idle, Next::Idle));
        assert_eq!(first, Next::Message("m".into()));
        assert_eq!(second, Next::Closed);
        assert_eq!(outbox.next(Duration::from_millis(1)), Next::Closed);
    }
}
