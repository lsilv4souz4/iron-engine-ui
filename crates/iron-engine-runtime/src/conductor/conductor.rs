//! Isolated state with a mailbox (Swift `actor` equivalent).
use crate::conductor::cancel::TaskHandle;
use crate::conductor::clock::Clock;
use crate::conductor::mailbox::Received;
use crate::conductor::registry::{ConductorEnd, Life};
use crate::conductor::timer::{
    run_timer, timer_handle, timer_token, Deadline, TimerEntry, TimerJob, TimerKind, TimerObserver,
    TimerQueue, MIN_PERIOD,
};
use crate::conductor::{CancellationToken, Mailbox, MailboxError, Overflow, Reply};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Message<S> = Box<dyn FnOnce(&mut S) + Send>;

/// Timers of one conductor and the clock they count with.
struct Timers<S> {
    queue: Arc<Mutex<TimerQueue<S>>>,
    clock: Clock,
    observer: Arc<Mutex<Option<TimerObserver>>>,
}

impl<S> Clone for Timers<S> {
    fn clone(&self) -> Self {
        Self {
            queue: self.queue.clone(),
            clock: self.clock.clone(),
            observer: self.observer.clone(),
        }
    }
}

impl<S> Timers<S> {
    fn new(capacity: usize) -> Self {
        Self {
            queue: Arc::new(Mutex::new(TimerQueue::new(capacity))),
            clock: Clock::current(),
            observer: Arc::new(Mutex::new(None)),
        }
    }
    fn next_deadline(&self) -> Option<Duration> {
        let (next, dead) = crate::conductor::lock(&self.queue).next_deadline();
        drop(dead);
        next
    }
    /// Runs the timers due now (not the ones they schedule); returns how
    /// many ran. Leaves `life` marked busy from now: what runs next is a
    /// message, or the caller marks it idle.
    fn run_due(&self, state: &mut S, life: &Life) -> usize {
        let now = self.clock.now();
        life.busy(now);
        let due = crate::conductor::lock(&self.queue).due_count(now);
        if due == 0 {
            return 0;
        }
        let observer = crate::conductor::lock(&self.observer).clone();
        let mut ran = 0;
        for _ in 0..due {
            let Some(timer) = crate::conductor::lock(&self.queue).pop_due(now) else {
                break;
            };
            if let Some(fire) = run_timer(&self.queue, &self.clock, timer, state) {
                ran += 1;
                if let Some(observer) = &observer {
                    observer(&fire);
                }
                life.busy(self.clock.now());
            }
        }
        ran
    }
    fn clear(&self) {
        let cleared = crate::conductor::lock(&self.queue).clear();
        drop(cleared);
    }
}

/// Owns state `S`; messages run one at a time, in order, on the conductor's
/// own thread (or inline, see [`Conductor::spawn_inline`]).
pub struct Conductor<S> {
    state: S,
    mailbox: Mailbox<Message<S>>,
    token: CancellationToken,
    timers: Timers<S>,
    life: Arc<Life>,
    /// Closes, records the end and tells who asked, when dropped.
    _exit: Exit<S>,
    /// In [`conductors`](crate::conductor::conductors) while it lives.
    _listed: crate::conductor::registry::Listed,
}

impl<S> std::fmt::Debug for Conductor<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conductor")
            .field("pending", &self.mailbox.len())
            .finish()
    }
}

/// `Clone + Send + Sync` address of a conductor.
#[must_use = "a handle only sends messages; dropping it unused does nothing"]
pub struct ConductorHandle<S> {
    mailbox: Mailbox<Message<S>>,
    token: CancellationToken,
    timers: Timers<S>,
    life: Arc<Life>,
}

impl<S> Clone for ConductorHandle<S> {
    fn clone(&self) -> Self {
        Self {
            mailbox: self.mailbox.clone(),
            token: self.token.clone(),
            timers: self.timers.clone(),
            life: self.life.clone(),
        }
    }
}
impl<S> std::fmt::Debug for ConductorHandle<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConductorHandle")
            .field("pending", &self.mailbox.len())
            .field("cancelled", &self.token.is_cancelled())
            .finish()
    }
}

impl<S: 'static> ConductorHandle<S> {
    /// Fire-and-forget message. Never waits: under [`Overflow::Wait`] a full
    /// mailbox is refused with [`MailboxError::Full`] exactly like
    /// [`Overflow::Fail`]; only [`Mailbox::send_timeout`] waits for room.
    /// ```
    /// use iron_engine_runtime::conductor::{Conductor, MailboxError, Overflow};
    ///
    /// let (mut conductor, handle) = Conductor::spawn_inline(Vec::<&str>::new(), 8, Overflow::Fail);
    /// handle.tell(|log| log.push("primeiro"))?;
    /// conductor.run_until_idle();
    /// assert_eq!(conductor.state(), &vec!["primeiro"]);
    /// # Ok::<(), MailboxError>(())
    /// ```
    pub fn tell(&self, f: impl FnOnce(&mut S) + Send + 'static) -> Result<(), MailboxError> {
        if self.token.is_cancelled() {
            return Err(MailboxError::Closed);
        }
        self.mailbox.send(Box::new(f))
    }
    /// Like [`tell`](Self::tell), but the message is skipped if it would
    /// start after `deadline`.
    pub fn tell_before(
        &self,
        deadline: Deadline,
        f: impl FnOnce(&mut S) + Send + 'static,
    ) -> Result<(), MailboxError> {
        self.tell(move |state| {
            if !deadline.is_expired() {
                f(state);
            }
        })
    }
    /// Message with an answer.
    pub fn ask<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut S) -> R + Send + 'static,
    ) -> Result<Reply<R>, MailboxError> {
        let (tx, rx) = Reply::channel();
        self.tell(move |state| tx.send(f(state)))?;
        Ok(rx)
    }
    /// Token cancelled when the conductor stops; pass children of it to
    /// long-running work started by messages.
    pub fn token(&self) -> &CancellationToken {
        &self.token
    }
    /// Runs `f` once, when the conductor ends, with the reason and how many
    /// messages never ran; at once if it already ended. For the owner that
    /// must react to a death nobody asked about (a message that panicked):
    /// start another conductor, tell the user, wake the host.
    ///
    /// It runs on the thread that ends the conductor, after the state was
    /// dropped and the mailbox closed; a panic in it is contained. Several
    /// callers may register.
    /// ```
    /// use iron_engine_runtime::conductor::{Conductor, EndReason, Overflow};
    /// use std::sync::mpsc;
    ///
    /// let (conductor, handle) = Conductor::spawn_inline(0_u32, 8, Overflow::Fail);
    /// let (tx, rx) = mpsc::channel();
    /// handle.on_end(move |end| {
    ///     let _ = tx.send(end.reason);
    /// });
    /// drop(conductor);
    /// assert_eq!(rx.try_recv(), Ok(EndReason::Stopped));
    /// ```
    pub fn on_end(&self, f: impl FnOnce(&ConductorEnd) + Send + 'static) {
        self.life.on_end(Box::new(f));
    }
    /// Current reading of the conductor's clock.
    pub fn now(&self) -> Duration {
        self.timers.clock.now()
    }
    /// Runs `f` on the conductor's state once, `delay` from now. The worker
    /// waits for "next message or next deadline" in one timed receive: no
    /// thread per timer. Dropping the handle cancels it; timers are dropped
    /// when the conductor stops.
    /// ```
    /// use iron_engine_runtime::conductor::{Conductor, MailboxError, Overflow};
    /// use std::time::Duration;
    ///
    /// let (mut conductor, handle) = Conductor::spawn_inline(0_u32, 8, Overflow::Fail);
    /// let _timer = handle.run_after(Duration::ZERO, |contador| *contador += 1)?;
    /// conductor.run_until_idle();
    /// assert_eq!(*conductor.state(), 1);
    /// # Ok::<(), MailboxError>(())
    /// ```
    pub fn run_after(
        &self,
        delay: Duration,
        f: impl FnOnce(&mut S) + Send + 'static,
    ) -> Result<TaskHandle, MailboxError> {
        self.schedule(delay, TimerJob::Once(Box::new(f)))
    }
    /// Installs (or with `None` removes) the callback told about every timer
    /// fire of this conductor, after its job, on the conductor's thread (see
    /// [`TimerFire`](crate::conductor::timer::TimerFire)). Read once per batch of due
    /// timers; nothing runs at rest.
    pub fn set_timer_observer(&self, observer: Option<TimerObserver>) {
        *crate::conductor::lock(&self.timers.observer) = observer;
    }
    /// Runs `f` every `period` (at least [`MIN_PERIOD`]), first after one
    /// period; missed ticks are coalesced (see [`timer`](crate::conductor::timer)).
    pub fn interval(
        &self,
        period: Duration,
        f: impl FnMut(&mut S) + Send + 'static,
    ) -> Result<TaskHandle, MailboxError> {
        let period = period.max(MIN_PERIOD);
        self.schedule(period, TimerJob::Every(Box::new(f), period))
    }
    fn schedule(&self, delay: Duration, job: TimerJob<S>) -> Result<TaskHandle, MailboxError> {
        if self.token.is_cancelled() || self.mailbox.is_closed() {
            return Err(MailboxError::Closed);
        }
        let token = timer_token(Some(&self.token));
        let at = self.timers.clock.now().saturating_add(delay);
        let kind = match &job {
            TimerJob::Every(..) => TimerKind::Interval,
            TimerJob::Once(_) => TimerKind::Once,
        };
        let entry = TimerEntry {
            job,
            token: token.clone(),
            kind,
            requested: delay,
        };
        let (id, earliest) = crate::conductor::lock(&self.timers.queue).schedule(at, entry)?;
        if earliest {
            // The worker may be waiting for a later deadline (or none).
            self.mailbox.kick();
        }
        Ok(timer_handle(Arc::downgrade(&self.timers.queue), id, token))
    }
}

/// Stops the conductor when dropped: new messages are refused, queued ones
/// still run, and the worker thread is joined. [`stop_now`](Self::stop_now)
/// and [`detach_now`](Self::detach_now) discard the queued ones instead.
pub struct ConductorGuard {
    stop: Option<Box<dyn FnOnce(Stop) + Send + Sync>>,
}

/// How a [`ConductorGuard`] stops its conductor.
struct Stop {
    /// Wait for the worker thread.
    join: bool,
    /// Drop the queued messages instead of running them.
    discard: bool,
}

impl ConductorGuard {
    /// Stops here instead of at drop.
    pub fn stop(self) {
        self.end(true, false);
    }
    /// Stops after the message that runs now: the queued ones and the
    /// timers are dropped (their replies resolve as
    /// [`ReplyError::Dropped`](crate::conductor::ReplyError::Dropped)) and
    /// the worker thread is joined. A message is never cut in half; a long
    /// one ends sooner if it looks at [`ConductorHandle::token`].
    ///
    /// For work whose result nobody wants any more. Work that must not be
    /// lost (a save) wants [`stop`](Self::stop).
    pub fn stop_now(self) {
        self.end(true, true);
    }
    /// [`stop_now`](Self::stop_now) without waiting for the thread, for the
    /// UI thread.
    pub fn detach_now(self) {
        self.end(false, true);
    }
    fn end(mut self, join: bool, discard: bool) {
        if let Some(stop) = self.stop.take() {
            stop(Stop { join, discard });
        }
    }
    /// Stops without waiting: new messages are refused, queued ones still
    /// run, and the worker thread ends by itself afterwards. Use it on the UI
    /// thread when the worker may be inside a slow call (disk, GPU poll).
    pub fn detach(self) {
        self.end(false, false);
    }
}

impl Drop for ConductorGuard {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop(Stop {
                join: true,
                discard: false,
            });
        }
    }
}

impl std::fmt::Debug for ConductorGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConductorGuard")
            .field("running", &self.stop.is_some())
            .finish()
    }
}

/// Runs when the conductor ends for any reason: its worker thread returned
/// or unwound, or its owner dropped an inline one.
struct Exit<S> {
    name: String,
    mailbox: Mailbox<Message<S>>,
    token: CancellationToken,
    timers: Timers<S>,
    life: Arc<Life>,
}

impl<S> Drop for Exit<S> {
    fn drop(&mut self) {
        self.token.cancel();
        // Closed first, so the count is final. It includes the messages the
        // worker took in its batch and did not start.
        self.mailbox.close();
        let lost = self.mailbox.len();
        drop(self.mailbox.close_and_drain());
        self.timers.clear();
        self.life
            .finish(&self.name, std::any::type_name::<S>(), lost);
    }
}

/// Marks the conductor idle when a run ends, and panicked when it unwinds.
struct Turn<'a>(&'a Life);

/// Messages an inline conductor runs for each reading of the clock: one per
/// message would cost more than a small message does.
const MESSAGES_PER_READING: usize = 32;

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.idle();
        if std::thread::panicking() {
            self.0.mark_panicked();
        }
    }
}

impl<S: Send + 'static> Conductor<S> {
    /// Starts a worker thread named `name` that owns `state`. The conductor
    /// counts its timers with the calling thread's [`Clock`] (virtual under
    /// a [`TestRuntime`](crate::conductor::TestRuntime)).
    pub fn spawn(
        name: &str,
        state: S,
        capacity: usize,
        overflow: Overflow,
    ) -> std::io::Result<(ConductorHandle<S>, ConductorGuard)> {
        let mailbox: Mailbox<Message<S>> = Mailbox::bounded(capacity, overflow);
        let token = CancellationToken::new();
        let timers = Timers::new(capacity);
        let life = Arc::new(Life::default());
        let handle = ConductorHandle {
            mailbox: mailbox.clone(),
            token: token.clone(),
            timers: timers.clone(),
            life: life.clone(),
        };
        let discard = Arc::new(AtomicBool::new(false));
        let worker_discard = discard.clone();
        let stop_timers = timers.clone();
        let exit = Exit {
            name: name.to_owned(),
            mailbox: mailbox.clone(),
            token: token.clone(),
            timers: timers.clone(),
            life: life.clone(),
        };
        let worker_mailbox = mailbox.clone();
        let listed = crate::conductor::registry::list(
            name,
            std::any::type_name::<S>(),
            true,
            mailbox.clone(),
            token.clone(),
            life.clone(),
            timers.clock.clone(),
        );
        let thread = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                // Listed until the worker ends.
                let _listed = listed;
                let _clock = match &timers.clock {
                    Clock::Virtual(clock) => Some(clock.enter()),
                    Clock::System => None,
                };
                // The batch is declared before the exit guard so it drops
                // after it: when a message panics, the guard cancels and
                // closes first, and only then do the messages still in the
                // batch drop and resolve their replies as dropped. Whoever
                // sees such a reply sees a closed conductor (before, the
                // reply could resolve while `tell` still succeeded).
                let mut batch = std::collections::VecDeque::new();
                // However the worker ends (also by a panicking message), the
                // conductor is dead: cancel, close and drop queued envelopes
                // so `tell` fails and pending replies resolve as dropped.
                let _exit = exit;
                // Before the state: a panic while the state drops counts too.
                let _turn = Turn(&life);
                let mut state = state;
                loop {
                    timers.run_due(&mut state, &life);
                    life.idle();
                    let deadline = timers.next_deadline();
                    match worker_mailbox.recv_batch_until(&timers.clock, deadline, &mut batch) {
                        Received::Message(()) => {
                            // One lock took the whole backlog; each message
                            // frees its room as it starts, and the timers
                            // keep their turn between messages.
                            life.busy(timers.clock.now());
                            while !worker_discard.load(Ordering::Acquire) {
                                let Some(message) = batch.pop_front() else {
                                    break;
                                };
                                worker_mailbox.finish_one();
                                message(&mut state);
                                timers.run_due(&mut state, &life);
                            }
                            if worker_discard.load(Ordering::Acquire) {
                                break;
                            }
                        }
                        Received::Closed => break,
                        Received::Woken => {}
                    }
                }
            })?;
        let thread = Arc::new(std::sync::Mutex::new(Some(thread)));
        let stop_token = token;
        let guard = ConductorGuard {
            stop: Some(Box::new(move |how: Stop| {
                if how.discard {
                    discard.store(true, Ordering::Release);
                }
                stop_token.cancel();
                mailbox.close();
                if how.discard {
                    stop_timers.clear();
                }
                let joined = crate::conductor::lock(&thread).take();
                if let Some(thread) = joined {
                    if how.join && thread.thread().id() != std::thread::current().id() {
                        let _ = thread.join();
                    }
                }
            })),
        };
        Ok((handle, guard))
    }
}

impl<S: 'static> Conductor<S> {
    /// Conductor without a thread: messages and due timers run when
    /// [`run_until_idle`] is called. Works where threads do not exist
    /// (single-threaded web) and gives deterministic tests.
    ///
    /// [`run_until_idle`]: Self::run_until_idle
    pub fn spawn_inline(
        state: S,
        capacity: usize,
        overflow: Overflow,
    ) -> (Self, ConductorHandle<S>) {
        let mailbox = Mailbox::bounded(capacity, overflow);
        let token = CancellationToken::new();
        let timers = Timers::new(capacity);
        let life = Arc::new(Life::default());
        let handle = ConductorHandle {
            mailbox: mailbox.clone(),
            token: token.clone(),
            timers: timers.clone(),
            life: life.clone(),
        };
        let exit = Exit {
            name: "inline".to_owned(),
            mailbox: mailbox.clone(),
            token: token.clone(),
            timers: timers.clone(),
            life: life.clone(),
        };
        let listed = crate::conductor::registry::list(
            "inline",
            std::any::type_name::<S>(),
            false,
            mailbox.clone(),
            token.clone(),
            life.clone(),
            timers.clock.clone(),
        );
        (
            Self {
                state,
                mailbox,
                token,
                timers,
                life,
                _exit: exit,
                _listed: listed,
            },
            handle,
        )
    }
    /// Runs the due timers and every queued message, including ones queued
    /// by the messages. Returns how many ran.
    pub fn run_until_idle(&mut self) -> usize {
        let _turn = Turn(&self.life);
        // Reads the clock, so the first messages need no reading of their own.
        let timers = self.timers.run_due(&mut self.state, &self.life);
        let mut messages = 0;
        while let Some(message) = self.mailbox.try_recv() {
            if messages > 0 && messages % MESSAGES_PER_READING == 0 {
                self.life.busy(self.timers.clock.now());
            }
            message(&mut self.state);
            messages += 1;
        }
        timers + messages
    }
    /// Earliest timer deadline (a clock reading), for an inline conductor's
    /// owner to know when to call [`run_until_idle`](Self::run_until_idle).
    pub fn next_deadline(&self) -> Option<Duration> {
        self.timers.next_deadline()
    }
    /// Read access to the state owned by the conductor.
    pub fn state(&self) -> &S {
        &self.state
    }
    /// Refuses new messages and drops the timers; queued messages still run
    /// on the next `run_until_idle`.
    pub fn stop(&self) {
        self.token.cancel();
        self.mailbox.close();
        self.timers.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn threaded_conductor_serializes_messages_without_user_locks() -> std::io::Result<()> {
        let (handle, guard) = Conductor::spawn("test-counter", 0u64, 64, Overflow::Wait)?;
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let h = handle.clone();
                std::thread::spawn(move || {
                    for _ in 0..100 {
                        while h.tell(|n| *n += 1).is_err() {
                            std::thread::yield_now();
                        }
                    }
                })
            })
            .collect();
        for w in workers {
            let _ = w.join();
        }
        let total = handle
            .ask(|n| *n)
            .map(|r| r.recv_timeout(Duration::from_secs(5)));
        assert_eq!(total, Ok(Ok(400)));
        guard.stop();
        assert_eq!(handle.tell(|_| {}), Err(MailboxError::Closed));
        assert!(handle.token().is_cancelled());
        Ok(())
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn detached_conductor_finishes_queued_work_without_blocking_the_caller() -> std::io::Result<()>
    {
        let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<u8>();
        let (handle, guard) = Conductor::spawn("test-detach", (), 4, Overflow::Fail)?;
        let _ = handle.tell(move |_| {
            let _ = gate_rx.recv();
            let _ = done_tx.send(1);
        });
        guard.detach(); // returns although the worker is blocked
        assert_eq!(handle.tell(|_| {}), Err(MailboxError::Closed));
        let _ = gate_tx.send(());
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(5)), Ok(1));
        Ok(())
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn backlog_taken_in_one_batch_keeps_order_capacity_and_stop_semantics() -> std::io::Result<()> {
        let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
        let (handle, guard) = Conductor::spawn("test-batch", Vec::<u32>::new(), 4, Overflow::Fail)?;
        // The first message blocks the worker; the rest pile up behind it.
        assert!(handle
            .tell(move |log| {
                let _ = gate_rx.recv();
                log.push(0);
            })
            .is_ok());
        let mut accepted = 1;
        for i in 1..=8 {
            if handle.tell(move |log| log.push(i)).is_ok() {
                accepted += 1;
            }
        }
        // The running message may or may not have left the queue yet, but the
        // capacity (4) bounds what is held.
        assert!((4..=5).contains(&accepted), "accepted {accepted}");
        let _ = gate_tx.send(());
        let mut asked = None;
        for _ in 0..500 {
            if let Ok(r) = handle.ask(|log| log.clone()) {
                asked = Some(r);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let log = asked.map(|r| r.recv_timeout(Duration::from_secs(5)));
        let Some(Ok(log)) = log else {
            return Err(std::io::Error::other("no answer"));
        };
        assert!(log.windows(2).all(|w| w[0] < w[1]), "FIFO broken: {log:?}");
        assert_eq!(log.len(), accepted);
        guard.stop();
        Ok(())
    }

    #[test]
    fn inline_conductor_is_deterministic() {
        let (mut conductor, handle) = Conductor::spawn_inline(Vec::new(), 8, Overflow::Fail);
        let again = handle.clone();
        let _ = handle.tell(move |log: &mut Vec<u8>| {
            log.push(1);
            let _ = again.tell(|log| log.push(2));
        });
        let reply = handle.ask(|log: &mut Vec<u8>| log.len());
        assert_eq!(conductor.run_until_idle(), 3);
        assert_eq!(conductor.state(), &vec![1, 2]);
        assert_eq!(reply.ok().and_then(|r| r.try_take()), Some(Ok(1)));
        conductor.stop();
        assert_eq!(handle.tell(|_| {}), Err(MailboxError::Closed));
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    #[allow(clippy::panic)]
    fn a_panicking_message_closes_the_conductor_and_resolves_queued_replies() -> std::io::Result<()>
    {
        let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
        let (handle, _guard) = Conductor::spawn("test-panic", 0u8, 8, Overflow::Fail)?;
        let _ = handle.tell(move |_| {
            let _ = gate_rx.recv();
            panic!("message panics on purpose");
        });
        // Queued behind the panicking message.
        let queued = handle.ask(|n| *n);
        assert!(queued.is_ok());
        let _ = gate_tx.send(());
        let reply = queued.map_err(|_| std::io::Error::other("ask"))?;
        assert_eq!(
            reply.recv_timeout(Duration::from_secs(5)),
            Err(crate::conductor::ReplyError::Dropped),
            "the queued reply must resolve, not time out"
        );
        assert!(handle.token().is_cancelled());
        assert_eq!(handle.tell(|_| {}), Err(MailboxError::Closed));
        assert!(handle.ask(|n| *n).is_err());
        Ok(())
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn actor_timers_fire_on_virtual_time_without_a_thread_per_timer() -> std::io::Result<()> {
        let rt = crate::conductor::TestRuntime::new();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<(&str, Duration)>();
        let (handle, guard) = Conductor::spawn("test-timers", done_tx, 8, Overflow::Fail)?;
        let to_io = |e: MailboxError| std::io::Error::other(e.to_string());
        let once = handle
            .run_after(Duration::from_secs(2), |tx| {
                let _ = tx.send(("once", crate::conductor::clock_now()));
            })
            .map_err(to_io)?;
        let tick = handle
            .interval(Duration::from_secs(1), |tx| {
                let _ = tx.send(("tick", crate::conductor::clock_now()));
            })
            .map_err(to_io)?;
        let real = Duration::from_secs(5);
        // The worker waits for its earliest deadline (1 s) on the virtual clock.
        assert!(rt.clock().wait_for_deadline(Duration::from_secs(1), real));
        rt.advance(Duration::from_secs(1));
        assert_eq!(
            done_rx.recv_timeout(real),
            Ok(("tick", Duration::from_secs(1)))
        );
        assert!(rt.clock().wait_for_deadline(Duration::from_secs(2), real));
        rt.advance(Duration::from_secs(1));
        let mut at_two = vec![done_rx.recv_timeout(real), done_rx.recv_timeout(real)];
        at_two.sort_by_key(|e| e.ok().map(|(name, _)| name));
        assert_eq!(
            at_two,
            vec![
                Ok(("once", Duration::from_secs(2))),
                Ok(("tick", Duration::from_secs(2)))
            ]
        );
        drop(tick);
        assert!(!once.is_cancelled());
        assert!(rt.clock().wait_for_sleepers(0, real));
        rt.advance(Duration::from_secs(10));
        assert_eq!(
            done_rx.recv_timeout(Duration::from_millis(20)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout),
            "the interval stopped with its handle"
        );
        // Messages still flow; a deadline drops a late one.
        let late = Deadline::after(Duration::from_secs(1));
        rt.advance(Duration::from_secs(2));
        handle
            .tell_before(late, |tx| {
                let _ = tx.send(("late", Duration::ZERO));
            })
            .map_err(to_io)?;
        let answer = handle.ask(|_| 7).map_err(to_io)?;
        assert_eq!(answer.recv_timeout(real), Ok(7));
        assert!(done_rx.try_recv().is_err(), "the late message was skipped");
        guard.stop();
        assert_eq!(
            handle.run_after(Duration::ZERO, |_| {}).err(),
            Some(MailboxError::Closed)
        );
        Ok(())
    }

    #[test]
    fn inline_conductor_runs_due_timers() -> Result<(), MailboxError> {
        let rt = crate::conductor::TestRuntime::new();
        let (mut conductor, handle) = Conductor::spawn_inline(Vec::new(), 8, Overflow::Fail);
        let _t = handle.run_after(Duration::from_millis(30), |log: &mut Vec<u8>| log.push(1))?;
        assert_eq!(conductor.next_deadline(), Some(Duration::from_millis(30)));
        assert_eq!(conductor.run_until_idle(), 0);
        rt.advance(Duration::from_millis(30));
        assert_eq!(conductor.run_until_idle(), 1);
        assert_eq!(conductor.state(), &vec![1]);
        assert_eq!(conductor.next_deadline(), None);
        Ok(())
    }

    #[test]
    fn actor_timer_fires_reach_the_observer_with_their_lateness() -> Result<(), MailboxError> {
        use crate::conductor::timer::{TimerFire, TimerKind};
        let rt = crate::conductor::TestRuntime::new();
        let (mut conductor, handle) = Conductor::spawn_inline(Vec::new(), 8, Overflow::Fail);
        let fires: Arc<Mutex<Vec<TimerFire>>> = Arc::default();
        let sink = fires.clone();
        handle.set_timer_observer(Some(Arc::new(move |fire: &TimerFire| {
            crate::conductor::lock(&sink).push(*fire);
        })));
        let _tick = handle.interval(Duration::from_millis(10), |log: &mut Vec<u8>| log.push(1))?;
        rt.advance(Duration::from_millis(14));
        assert_eq!(conductor.run_until_idle(), 1);
        rt.advance(Duration::from_millis(30));
        assert_eq!(conductor.run_until_idle(), 1);
        let got = crate::conductor::lock(&fires).clone();
        assert_eq!(got.len(), 2);
        assert_eq!(
            (
                got[0].kind,
                got[0].period,
                got[0].lateness(),
                got[0].coalesced
            ),
            (
                TimerKind::Interval,
                Duration::from_millis(10),
                Duration::from_millis(4),
                0
            )
        );
        // Deadline 20, ran at 44: ticks 30 and 40 were coalesced.
        assert_eq!(
            (got[1].lateness(), got[1].coalesced),
            (Duration::from_millis(24), 2)
        );
        handle.set_timer_observer(None);
        rt.advance(Duration::from_millis(10));
        assert_eq!(conductor.run_until_idle(), 1);
        assert_eq!(crate::conductor::lock(&fires).len(), 2);
        Ok(())
    }
}
