//! Owner of the UI queue and timers (MainConductor).
use super::*;

/// Owner of the UI-thread mailbox and timer queue. Not `Send`: it lives on
/// the UI thread.
pub struct MainConductor<C: ?Sized> {
    pub(super) shared: Arc<Shared<C>>,
    pub(super) draining: std::cell::Cell<bool>,
    /// Buffer of the jobs taken from a lane for one round, kept between
    /// drains so a round allocates nothing.
    pub(super) batch: std::cell::Cell<VecDeque<Envelope<C>>>,
    /// Timer epoch when the last drain computed its `next_deadline`.
    pub(super) drained_epoch: std::cell::Cell<u64>,
    /// Called after every timer fire; see [`MainConductor::set_timer_observer`].
    pub(super) observer: std::cell::RefCell<Option<TimerObserver>>,
    /// Origins of the posted jobs run since the last
    /// [`take_job_origins`](Self::take_job_origins) (distinct, bounded).
    pub(super) origins: std::cell::RefCell<Vec<&'static std::panic::Location<'static>>>,
    pub(super) _not_send: PhantomData<Rc<()>>,
}

impl<C: ?Sized> std::fmt::Debug for MainConductor<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MainConductor")
            .field("pending", &self.shared.pending())
            .field("timers", &lock(&self.shared.timers).len())
            .finish()
    }
}

impl<C: ?Sized> MainConductor<C> {
    /// Where the posted jobs run since the last call were posted
    /// (distinct, at most 16), while [`set_job_origin_tracking`] is on.
    /// Telemetry names with it the job that woke a frame at rest.
    pub fn take_job_origins(&self) -> Vec<&'static std::panic::Location<'static>> {
        std::mem::take(&mut *self.origins.borrow_mut())
    }
    pub(super) fn driver_id(&self) -> usize {
        Arc::as_ptr(&self.shared) as *const () as usize
    }
}

impl<C: ?Sized> Drop for MainConductor<C> {
    /// The owner is gone, so nobody will drain: later `post`s fail with
    /// [`MailboxError::Closed`], queued jobs and timers are dropped, which
    /// resolves pending [`Reply`]s of `ask` as dropped instead of hanging.
    fn drop(&mut self) {
        uninstall_main_driver(self.driver_id());
        drop(self.shared.urgent.close_and_drain());
        drop(self.shared.mailbox.close_and_drain());
        let timers = lock(&self.shared.timers).clear();
        drop(timers);
        let ready = std::mem::take(&mut *lock(&self.shared.ready));
        drop(ready);
    }
}

impl<C: ?Sized + 'static> MainConductor<C> {
    /// Two lanes ([`Priority::Urgent`] and [`Priority::Normal`]) of
    /// `capacity` jobs each, refusing new jobs when full, and a timer queue
    /// of the same capacity. The capacities are separate on purpose: a
    /// flood of normal jobs (progress, telemetry) must never make an input
    /// job be refused. Counts with this thread's [`Clock`] (virtual under a
    /// [`TestRuntime`](crate::conductor::TestRuntime)).
    ///
    /// It also becomes the driver of the [`sleep`](crate::conductor::timer::sleep)s
    /// polled on this thread outside `block_on` (the last conductor created
    /// on a thread wins; dropping it removes it).
    pub fn new(capacity: usize) -> Self {
        Self::with_clock(capacity, Clock::current())
    }
    /// Like [`new`](Self::new) with an explicit clock.
    pub fn with_clock(capacity: usize, clock: Clock) -> Self {
        let timers = TimerQueue::new(capacity);
        let timer_epoch = timers.epoch();
        let shared = Arc::new(Shared {
            urgent: Mailbox::bounded(capacity, Overflow::Fail),
            mailbox: Mailbox::bounded(capacity, Overflow::Fail),
            wake_pending: AtomicBool::new(false),
            notifier: RwLock::new(None),
            clock,
            timers: Arc::new(Mutex::new(timers)),
            timer_epoch,
            ready: Mutex::new(VecDeque::new()),
            draining: AtomicBool::new(false),
        });
        let weak = Arc::downgrade(&shared);
        let driver: MainSleepDriver = Rc::new(move |at, waker: Arc<Mutex<Waker>>| {
            let handle = MainHandle {
                shared: weak.upgrade()?,
            };
            let wake = move |_: &mut C| {
                let waker = lock(&waker).clone();
                waker.wake();
            };
            let now = handle.now();
            handle
                .schedule_at(
                    None,
                    now,
                    at,
                    TimerJob::Once(Box::new(wake)),
                    TimerKind::Sleep,
                )
                .ok()
        });
        let conductor = Self {
            shared,
            draining: std::cell::Cell::new(false),
            batch: std::cell::Cell::new(VecDeque::new()),
            drained_epoch: std::cell::Cell::new(0),
            observer: std::cell::RefCell::new(None),
            origins: std::cell::RefCell::new(Vec::new()),
            _not_send: PhantomData,
        };
        install_main_driver(conductor.driver_id(), driver);
        conductor
    }
    /// A `Clone + Send + Sync` handle that posts jobs from any thread.
    pub fn handle(&self) -> MainHandle<C> {
        MainHandle {
            shared: self.shared.clone(),
        }
    }
    /// The clock the timers count with.
    pub fn clock(&self) -> &Clock {
        &self.shared.clock
    }
    /// Current reading of [`clock`](Self::clock).
    pub fn now(&self) -> Duration {
        self.shared.clock.now()
    }
    /// Earliest timer deadline (a [`clock`](Self::clock) reading), or `None`
    /// when no timer is scheduled: the host then sleeps without a timeout.
    /// Cancelled timers are discarded here, so they never wake the host.
    /// Right after a drain, [`DrainReport::next_deadline`] carries the same
    /// value without locking the timer queue again.
    pub fn next_deadline(&self) -> Option<Duration> {
        let (next, dead) = lock(&self.shared.timers).next_deadline();
        drop(dead);
        next
    }
    /// Time from now to [`next_deadline`](Self::next_deadline) (zero when a
    /// timer is already due). What the host passes to its sleep:
    /// `ControlFlow::WaitUntil(now + d)` natively, one `setTimeout(d)` on
    /// the web; `None` means `ControlFlow::Wait`.
    pub fn time_until_next_timer(&self) -> Option<Duration> {
        self.next_deadline()
            .map(|at| at.saturating_sub(self.shared.clock.now()))
    }
    /// Scheduled timers (cancelled ones may linger until the next
    /// [`next_deadline`](Self::next_deadline)).
    pub fn timers(&self) -> usize {
        lock(&self.shared.timers).len()
    }
    /// Installs (or with `None` removes) the callback told about every timer
    /// fire of this conductor, after its job, with the deadline and the
    /// instant the job started on [`clock`](Self::clock) (see
    /// [`TimerFire`](crate::conductor::timer::TimerFire)). Hosts forward it into their
    /// telemetry. Without an observer a fire costs one `Option` test more;
    /// with one, one call per fire and nothing at rest.
    pub fn set_timer_observer(&self, observer: Option<TimerObserver>) {
        *self.observer.borrow_mut() = observer;
    }
    /// True when a timer observer is installed.
    pub fn has_timer_observer(&self) -> bool {
        self.observer.borrow().is_some()
    }
    /// Installs the callback that wakes the host when jobs arrive (once per burst).
    pub fn set_wake_notifier(&self, notifier: WakeNotifier) {
        *crate::conductor::write(&self.shared.notifier) = Some(notifier);
        // A post or wake that happened before the notifier existed left
        // `wake_pending` set without anyone having been told: always reset it,
        // then wake right away if work is already queued.
        self.shared.wake_pending.store(false, Ordering::Release);
        if self.shared.pending() > 0 || !lock(&self.shared.ready).is_empty() {
            self.handle().wake();
        }
    }
}
