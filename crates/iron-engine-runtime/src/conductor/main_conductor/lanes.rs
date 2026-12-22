//! Lanes of the UI queue: priority, envelope and shared state.
use super::*;

/// Called (from any thread) when work arrives and the UI thread should drain.
/// Hosts typically send an event-loop user event from it.
pub type WakeNotifier = Arc<dyn Fn() + Send + Sync>;

pub(super) type Job<C> = Box<dyn FnOnce(&mut C) + Send>;

/// Items one listener of [`MainHandle::listen`] delivers per run before
/// yielding to the rest of the drain (it is re-queued, so nothing is lost).
/// A listener run counts as one job of the [`DrainBudget`] however many
/// items it delivered, so one drain delivers at most
/// `max_jobs * MAX_ITEMS_PER_LISTENER_RUN` items.
pub const MAX_ITEMS_PER_LISTENER_RUN: usize = 64;

/// Jobs between two readings of the clock inside a drain (see
/// [`DrainBudget::max_time`]): the clock is read after the first job and
/// then every `CLOCK_CHECK_INTERVAL` jobs, so a drain of cheap jobs is not
/// dominated by clock reads. A drain overshoots `max_time` by at most the
/// cost of `CLOCK_CHECK_INTERVAL - 1` jobs.
pub const CLOCK_CHECK_INTERVAL: usize = 8;

/// Lane of a job posted to the UI thread (two queues).
///
/// Each drain round runs every queued `Urgent` job before the due timers,
/// the woken listeners and the `Normal` jobs, so input never waits behind a
/// flood of progress or telemetry jobs. The other way round is bounded too:
/// a drain whose budget ends on urgent work still runs one timer, one
/// listener and one `Normal` job ([`DrainReport::past_budget`]). Within a
/// lane jobs keep FIFO order.
/// The lanes have separate capacities (see [`MainConductor::new`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Priority {
    /// Work that originates from the user: input forwarded from another
    /// thread, accessibility actions, IME text, paste.
    Urgent,
    /// Everything else: progress, telemetry, persistence replies, wakes.
    #[default]
    Normal,
}

pub(super) struct Envelope<C: ?Sized> {
    pub(super) job: Job<C>,
    pub(super) token: Option<CancellationToken>,
    /// Where the job was posted, kept only while job origins are
    /// tracked ([`set_job_origin_tracking`]).
    pub(super) origin: Option<&'static std::panic::Location<'static>>,
    /// The operation current where the job was posted
    /// ([`operation::current`](crate::conductor::operation::current)); it
    /// is current again while the job runs. 0: none.
    pub(super) operation: u64,
}

/// On while some telemetry wants to know which posted job woke a
/// frame. Off (the default), a post costs one relaxed atomic load.
static JOB_ORIGIN_TRACKING: AtomicBool = AtomicBool::new(false);

/// Turns on or off, for every main conductor of the process, the record of
/// where each job was posted ([`MainConductor::take_job_origins`]). The
/// host turns it on with its telemetry.
pub fn set_job_origin_tracking(enabled: bool) {
    JOB_ORIGIN_TRACKING.store(enabled, Ordering::Relaxed);
}

/// The caller of the outermost `#[track_caller]` post, when tracked.
#[track_caller]
pub(super) fn job_origin() -> Option<&'static std::panic::Location<'static>> {
    // Not `.then(Location::caller)`: called through `FnOnce`, it would
    // name the standard library instead of the post site.
    if JOB_ORIGIN_TRACKING.load(Ordering::Relaxed) {
        Some(std::panic::Location::caller())
    } else {
        None
    }
}

/// Distinct origins kept between two [`MainConductor::take_job_origins`].
pub(super) const JOB_ORIGIN_CAPACITY: usize = 16;

/// A listener whose source has something new; run by the drain.
pub(super) trait Ready<C: ?Sized>: Send + Sync {
    fn run(self: Arc<Self>, ctx: &mut C);
}

pub(super) struct Shared<C: ?Sized> {
    /// `Priority::Urgent` lane.
    pub(super) urgent: Mailbox<Envelope<C>>,
    /// `Priority::Normal` lane.
    pub(super) mailbox: Mailbox<Envelope<C>>,
    pub(super) wake_pending: AtomicBool,
    /// Read on every first wake of a burst (no exclusive lock on that path);
    /// written only by [`MainConductor::set_wake_notifier`].
    pub(super) notifier: RwLock<Option<WakeNotifier>>,
    /// Time source of the timers and of the drain budget.
    pub(super) clock: Clock,
    pub(super) timers: Arc<Mutex<TimerQueue<C>>>,
    /// The timer queue's change counter, readable without its lock.
    pub(super) timer_epoch: Arc<AtomicU64>,
    /// Listeners woken since the last drain, each at most once.
    pub(super) ready: Mutex<VecDeque<Arc<dyn Ready<C>>>>,
    /// True while the owner drains: the host recomputes its sleep right
    /// after (from [`DrainReport::next_deadline`]), so a new timer needs no
    /// extra wake-up.
    pub(super) draining: AtomicBool,
}

impl<C: ?Sized> Shared<C> {
    pub(super) fn lane(&self, priority: Priority) -> &Mailbox<Envelope<C>> {
        match priority {
            Priority::Urgent => &self.urgent,
            Priority::Normal => &self.mailbox,
        }
    }
    pub(super) fn pending(&self) -> usize {
        self.urgent.len() + self.mailbox.len()
    }
    pub(super) fn is_closed(&self) -> bool {
        self.mailbox.is_closed()
    }
}
