//! One-shot reply channel that is both blocking and a `Future`.
use crate::conductor::clock::{Clock, VirtualClock};
use crate::conductor::lock;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Why a [`Reply`] carries no value.
#[non_exhaustive]
pub enum ReplyError {
    /// The sender was dropped (job cancelled, conductor stopped) without
    /// answering.
    Dropped,
    /// No answer before the timeout.
    Timeout,
    /// The answer was already taken by an earlier read; it is given once.
    Taken,
}

impl std::fmt::Display for ReplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Dropped => write!(f, "reply dropped without an answer"),
            Self::Timeout => write!(f, "reply timed out"),
            Self::Taken => write!(f, "reply already taken"),
        }
    }
}
impl std::error::Error for ReplyError {}

#[derive(Debug)]
enum Slot<T> {
    Waiting,
    Ready(T),
    Dropped,
    Taken,
}

struct Shared<T> {
    /// The slot, the waker of an async receiver and whether a receiver is
    /// blocked on `ready` (only then is the condvar signalled).
    slot: Mutex<(Slot<T>, Option<Waker>, bool)>,
    ready: Condvar,
}

/// Receiving end of an answer.
pub struct Reply<T> {
    shared: Arc<Shared<T>>,
}

/// Sending end; dropping it without [`send`](Self::send) resolves the reply
/// with [`ReplyError::Dropped`].
pub struct ReplySender<T> {
    shared: Option<Arc<Shared<T>>>,
}

impl<T> std::fmt::Debug for Reply<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Reply")
    }
}
impl<T> std::fmt::Debug for ReplySender<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReplySender")
    }
}

impl<T> Reply<T> {
    /// Creates a connected sender and receiver pair.
    pub fn channel() -> (ReplySender<T>, Reply<T>) {
        let shared = Arc::new(Shared {
            slot: Mutex::new((Slot::Waiting, None, false)),
            ready: Condvar::new(),
        });
        (
            ReplySender {
                shared: Some(shared.clone()),
            },
            Reply { shared },
        )
    }
    /// Registers `waker` to be woken when the answer (or the drop of the
    /// sender) arrives; wakes it at once if it already arrived. Lets a UI
    /// widget sleep until the reply instead of polling `try_take` per frame.
    pub fn set_waker(&self, waker: std::task::Waker) {
        let mut guard = lock(&self.shared.slot);
        if matches!(guard.0, Slot::Waiting) {
            guard.1 = Some(waker);
        } else {
            drop(guard);
            waker.wake();
        }
    }
    /// Non-blocking check. `None` while still waiting.
    pub fn try_take(&self) -> Option<Result<T, ReplyError>> {
        let mut guard = lock(&self.shared.slot);
        match std::mem::replace(&mut guard.0, Slot::Taken) {
            Slot::Ready(value) => Some(Ok(value)),
            Slot::Dropped => Some(Err(ReplyError::Dropped)),
            Slot::Waiting => {
                guard.0 = Slot::Waiting;
                None
            }
            Slot::Taken => Some(Err(ReplyError::Taken)),
        }
    }
    /// Blocks the calling thread. Never call this on the UI thread for work
    /// that the UI thread itself must perform.
    ///
    /// Counts with this thread's [`Clock`](crate::conductor::Clock): portable (no
    /// `std::time::Instant`) and virtual under a
    /// [`TestRuntime`](crate::conductor::TestRuntime). A timeout too large to represent
    /// waits without limit.
    pub fn recv_timeout(self, timeout: Duration) -> Result<T, ReplyError> {
        self.wait_timeout(timeout)
    }
    /// [`recv_timeout`](Self::recv_timeout) that keeps the reply: after
    /// [`ReplyError::Timeout`] the answer can still be waited for again.
    pub fn wait_timeout(&self, timeout: Duration) -> Result<T, ReplyError> {
        let clock = Clock::current();
        let deadline = clock.deadline_after(timeout);
        if let Clock::Virtual(virtual_clock) = &clock {
            return self.recv_virtual(virtual_clock, deadline);
        }
        let mut guard = lock(&self.shared.slot);
        loop {
            match std::mem::replace(&mut guard.0, Slot::Taken) {
                Slot::Ready(value) => return Ok(value),
                Slot::Dropped => return Err(ReplyError::Dropped),
                Slot::Taken => return Err(ReplyError::Taken),
                Slot::Waiting => guard.0 = Slot::Waiting,
            }
            guard.2 = true;
            let Some(deadline) = deadline else {
                guard = self
                    .shared
                    .ready
                    .wait(guard)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                continue;
            };
            let now = clock.now();
            if now >= deadline {
                return Err(ReplyError::Timeout);
            }
            guard = self
                .shared
                .ready
                .wait_timeout(guard, deadline - now)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }
    /// Virtual-time wait: the thread parks; the sender's resolve and the
    /// clock's advance both unpark it (an unpark before the park is kept, so
    /// no wake-up is lost). Needs no `T: Send`.
    fn recv_virtual(
        &self,
        clock: &VirtualClock,
        deadline: Option<Duration>,
    ) -> Result<T, ReplyError> {
        let waker = crate::conductor::executor::thread_waker();
        loop {
            {
                let mut guard = lock(&self.shared.slot);
                match std::mem::replace(&mut guard.0, Slot::Taken) {
                    Slot::Ready(value) => return Ok(value),
                    Slot::Dropped => return Err(ReplyError::Dropped),
                    Slot::Taken => return Err(ReplyError::Taken),
                    Slot::Waiting => guard.0 = Slot::Waiting,
                }
                guard.1 = Some(waker.clone());
            }
            match deadline {
                None => std::thread::park(),
                Some(deadline) => match clock.register(None, deadline, waker.clone()) {
                    None => return Err(ReplyError::Timeout),
                    Some(key) => {
                        std::thread::park();
                        clock.unregister(key);
                    }
                },
            }
        }
    }
}

impl<T> Future for Reply<T> {
    type Output = Result<T, ReplyError>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut guard = lock(&self.shared.slot);
        match std::mem::replace(&mut guard.0, Slot::Taken) {
            Slot::Ready(value) => Poll::Ready(Ok(value)),
            Slot::Dropped => Poll::Ready(Err(ReplyError::Dropped)),
            Slot::Taken => Poll::Ready(Err(ReplyError::Taken)),
            Slot::Waiting => {
                guard.0 = Slot::Waiting;
                guard.1 = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

impl<T> ReplySender<T> {
    /// Delivers the answer and wakes the waiting side.
    pub fn send(mut self, value: T) {
        if let Some(shared) = self.shared.take() {
            Self::resolve(&shared, Slot::Ready(value));
        }
    }
    fn resolve(shared: &Shared<T>, slot: Slot<T>) {
        let (waker, blocked) = {
            let mut guard = lock(&shared.slot);
            if matches!(guard.0, Slot::Waiting) {
                guard.0 = slot;
            }
            (guard.1.take(), guard.2)
        };
        if blocked {
            shared.ready.notify_all();
        }
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Drop for ReplySender<T> {
    fn drop(&mut self) {
        if let Some(shared) = self.shared.take() {
            Self::resolve(&shared, Slot::Dropped);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn reply_resolves_blocking_async_and_on_drop() {
        let (tx, rx) = Reply::channel();
        std::thread::spawn(move || tx.send(7));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(7));

        let (tx, rx) = Reply::<u8>::channel();
        drop(tx);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)),
            Err(ReplyError::Dropped)
        );

        let (_tx, rx) = Reply::<u8>::channel();
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(5)),
            Err(ReplyError::Timeout)
        );

        let (tx, rx) = Reply::channel();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(10));
            tx.send("async");
        });
        assert_eq!(crate::conductor::block_on(rx), Ok("async"));
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn huge_timeout_does_not_overflow_and_still_resolves() {
        let (tx, rx) = Reply::channel();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(10));
            tx.send(1u8);
        });
        assert_eq!(rx.recv_timeout(Duration::MAX), Ok(1));
        let (tx, rx) = Reply::<u8>::channel();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(10));
            drop(tx);
        });
        assert_eq!(rx.recv_timeout(Duration::MAX), Err(ReplyError::Dropped));
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn recv_timeout_counts_with_the_virtual_clock() {
        let clock = crate::conductor::VirtualClock::new();
        let (tx, rx) = Reply::<u8>::channel();
        let waiter_clock = clock.clone();
        let waiter = std::thread::spawn(move || {
            let _guard = waiter_clock.enter();
            rx.recv_timeout(Duration::from_secs(30))
        });
        assert!(clock.wait_for_sleepers(1, Duration::from_secs(5)));
        clock.advance(Duration::from_secs(29));
        assert!(!waiter.is_finished(), "not before the virtual deadline");
        clock.advance(Duration::from_secs(1));
        assert_eq!(waiter.join().ok(), Some(Err(ReplyError::Timeout)));
        drop(tx);

        let _guard = clock.enter();
        let (tx, rx) = Reply::channel();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            tx.send(5u8);
        });
        assert_eq!(
            rx.recv_timeout(Duration::MAX),
            Ok(5),
            "no limit, no overflow"
        );
        let (tx, rx) = Reply::<u8>::channel();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            drop(tx);
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)),
            Err(ReplyError::Dropped),
            "an answer that never comes resolves without real waiting for 1 s"
        );
        let (_tx, rx) = Reply::<u8>::channel();
        assert_eq!(rx.recv_timeout(Duration::ZERO), Err(ReplyError::Timeout));
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 cannot block")]
    fn a_reply_can_be_waited_for_again_after_a_timeout() {
        let (tx, reply) = Reply::channel();
        let wait = Duration::from_millis(20);
        let started = crate::conductor::clock_now();
        assert_eq!(reply.wait_timeout(wait), Err(ReplyError::Timeout));
        assert!(
            crate::conductor::clock_now() - started >= wait,
            "it did wait"
        );
        assert_eq!(reply.try_take(), None, "still waiting");
        tx.send(6_u8);
        // Already here: no wait is needed.
        assert_eq!(reply.wait_timeout(Duration::ZERO), Ok(6));
        assert_eq!(reply.wait_timeout(wait), Err(ReplyError::Taken));
        assert_eq!(reply.try_take(), Some(Err(ReplyError::Taken)));
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 cannot block")]
    fn a_wait_ends_when_the_sender_goes_away() {
        let (tx, reply) = Reply::<u8>::channel();
        assert_eq!(
            reply.wait_timeout(Duration::from_millis(1)),
            Err(ReplyError::Timeout)
        );
        drop(tx);
        assert_eq!(
            reply.wait_timeout(Duration::from_secs(5)),
            Err(ReplyError::Dropped)
        );
    }

    /// The answer wakes a wait that is already blocked, long before its
    /// deadline.
    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn an_answer_wakes_a_blocked_wait() {
        let (tx, reply) = Reply::channel();
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            tx.send(8_u8);
        });
        let started = crate::conductor::clock_now();
        assert_eq!(reply.wait_timeout(Duration::from_secs(40)), Ok(8));
        assert!(crate::conductor::clock_now() - started < Duration::from_secs(20));
        assert!(sender.join().is_ok());
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 cannot block")]
    fn a_virtual_wait_keeps_the_reply_too() {
        let clock = VirtualClock::new();
        let _guard = clock.enter();
        let (tx, reply) = Reply::channel();
        assert_eq!(reply.wait_timeout(Duration::ZERO), Err(ReplyError::Timeout));
        tx.send(4_u8);
        assert_eq!(reply.wait_timeout(Duration::from_secs(9)), Ok(4));
        assert_eq!(
            reply.wait_timeout(Duration::from_secs(9)),
            Err(ReplyError::Taken)
        );
    }
}
