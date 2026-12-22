//! The conductors alive in the process, for diagnostics.
//!
//! A conductor lists itself when it is created and leaves when its worker
//! ends (or, for an inline one, when it is dropped). The list holds weak
//! references and is touched only then and by [`conductors`]: sending and
//! running messages do not know it exists.
//!
//! What a conductor is doing ([`ConductorInfo::busy_for`]) and how it ended
//! ([`ConductorEnd`]) live in its [`Life`], which the worker writes with
//! plain atomic stores: no ping, no thread woken to ask.
use crate::conductor::clock::Clock;
use crate::conductor::mailbox::MailboxStats;
use crate::conductor::{lock, CancellationToken, Mailbox};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// One live conductor ([`conductors`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConductorInfo {
    /// The name of its worker thread (`"inline"` for a conductor without
    /// one).
    pub name: String,
    /// The type of the state it owns.
    pub state: &'static str,
    /// Whether it runs on a thread of its own.
    pub threaded: bool,
    /// Its mailbox: backlog, capacity, largest backlog, overflows.
    pub mailbox: MailboxStats,
    /// Its token was cancelled (it is stopping, or a message panicked).
    pub cancelled: bool,
    /// How long the message (or timer) it runs now has run, on the
    /// conductor's clock; `None` while it waits. A value that keeps growing
    /// is a message that does not return. An inline conductor reads the clock
    /// once every 32 messages, so its value may include up to 31 before.
    pub busy_for: Option<Duration>,
}

/// Why a conductor ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EndReason {
    /// It was stopped, or its owner dropped it.
    Stopped,
    /// A message or a timer panicked.
    Panicked,
}

/// How one conductor ended ([`ended_conductors`],
/// [`ConductorHandle::on_end`](crate::conductor::ConductorHandle::on_end)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConductorEnd {
    /// Its name, as in [`ConductorInfo::name`].
    pub name: String,
    /// The type of the state it owned.
    pub state: &'static str,
    /// Why it ended.
    pub reason: EndReason,
    /// Messages accepted that never ran. The one that panicked is not
    /// counted: it started.
    pub lost: usize,
}

type OnEnd = Box<dyn FnOnce(&ConductorEnd) + Send>;

#[derive(Default)]
struct Ending {
    end: Option<ConductorEnd>,
    notify: Vec<OnEnd>,
}

/// What one conductor is doing and how it ended, shared by its worker, its
/// handles and the list.
#[derive(Default)]
pub(crate) struct Life {
    /// Clock reading (ns, plus 1) at the start of the message that runs now
    /// (or of one shortly before, inline); 0 while waiting.
    busy_since: AtomicU64,
    panicked: AtomicBool,
    ending: Mutex<Ending>,
}

impl Life {
    /// A message or timer starts at `now`.
    pub(crate) fn busy(&self, now: Duration) {
        let ns = u64::try_from(now.as_nanos()).unwrap_or(u64::MAX);
        self.busy_since
            .store(ns.saturating_add(1), Ordering::Relaxed);
    }
    pub(crate) fn idle(&self) {
        self.busy_since.store(0, Ordering::Relaxed);
    }
    fn busy_for(&self, clock: &Clock) -> Option<Duration> {
        match self.busy_since.load(Ordering::Relaxed) {
            0 => None,
            since => Some(clock.now().saturating_sub(Duration::from_nanos(since - 1))),
        }
    }
    pub(crate) fn mark_panicked(&self) {
        self.panicked.store(true, Ordering::Relaxed);
    }
    /// Runs `f` when the conductor ends, or now if it already did.
    pub(crate) fn on_end(&self, f: OnEnd) {
        let end = {
            let mut ending = lock(&self.ending);
            match ending.end.clone() {
                Some(end) => end,
                None => {
                    ending.notify.push(f);
                    return;
                }
            }
        };
        f(&end);
    }
    /// Records the end and tells who asked. A callback that panics is
    /// contained: this may run while the worker unwinds.
    pub(crate) fn finish(&self, name: &str, state: &'static str, lost: usize) {
        let end = ConductorEnd {
            name: name.to_owned(),
            state,
            reason: if self.panicked.load(Ordering::Relaxed) {
                EndReason::Panicked
            } else {
                EndReason::Stopped
            },
            lost,
        };
        self.idle();
        keep_end(&mut lock(&ENDED), end.clone());
        let notify = {
            let mut ending = lock(&self.ending);
            ending.end = Some(end.clone());
            std::mem::take(&mut ending.notify)
        };
        for f in notify {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&end)));
        }
    }
}

/// Most ends kept by [`ended_conductors`].
const ENDS_KEPT: usize = 32;

static ENDED: Mutex<Vec<ConductorEnd>> = Mutex::new(Vec::new());

/// Appends `end`; over the limit, the oldest ordinary end leaves first, so
/// ordinary stops do not push a panic out.
fn keep_end(ends: &mut Vec<ConductorEnd>, end: ConductorEnd) {
    ends.push(end);
    if ends.len() > ENDS_KEPT {
        let oldest = ends
            .iter()
            .position(|e| e.reason == EndReason::Stopped)
            .unwrap_or(0);
        ends.remove(oldest);
    }
}

/// How the last conductors ended, oldest first (32 are kept; ordinary stops
/// leave before panics). [`conductors`] lists only the living ones, so this
/// is where one that died shows.
/// ```
/// use iron_engine_runtime::conductor::{ended_conductors, Conductor, EndReason, Overflow};
///
/// let (conductor, handle) = Conductor::spawn_inline(0_i16, 4, Overflow::Fail);
/// let _ = handle.tell(|n| *n += 1);
/// drop(conductor);
/// let end = ended_conductors().into_iter().find(|e| e.state == "i16");
/// assert!(end.is_some_and(|e| e.reason == EndReason::Stopped && e.lost == 1));
/// ```
pub fn ended_conductors() -> Vec<ConductorEnd> {
    lock(&ENDED).clone()
}

trait Probe: Send + Sync {
    fn info(&self) -> ConductorInfo;
}

struct Entry<M> {
    name: String,
    state: &'static str,
    threaded: bool,
    mailbox: Mailbox<M>,
    token: CancellationToken,
    life: Arc<Life>,
    clock: Clock,
}

impl<M: Send> Probe for Entry<M> {
    fn info(&self) -> ConductorInfo {
        ConductorInfo {
            name: self.name.clone(),
            state: self.state,
            threaded: self.threaded,
            mailbox: self.mailbox.stats(),
            cancelled: self.token.is_cancelled(),
            busy_for: self.life.busy_for(&self.clock),
        }
    }
}

static LIST: Mutex<Vec<Weak<dyn Probe>>> = Mutex::new(Vec::new());

/// Keeps a conductor in the list while it lives.
pub(crate) struct Listed(#[allow(dead_code)] Arc<dyn Probe>);

impl std::fmt::Debug for Listed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Listed")
    }
}

/// Lists a conductor until the returned value is dropped.
pub(crate) fn list<M: Send + 'static>(
    name: &str,
    state: &'static str,
    threaded: bool,
    mailbox: Mailbox<M>,
    token: CancellationToken,
    life: Arc<Life>,
    clock: Clock,
) -> Listed {
    let entry: Arc<dyn Probe> = Arc::new(Entry {
        name: name.to_owned(),
        state,
        threaded,
        mailbox,
        token,
        life,
        clock,
    });
    let mut all = lock(&LIST);
    all.retain(|w| w.strong_count() > 0);
    all.push(Arc::downgrade(&entry));
    Listed(entry)
}

/// The conductors alive now, oldest first: name, state type, and what their
/// mailboxes hold. For telemetry and probes; starts nothing.
/// ```
/// use iron_engine_runtime::conductor::{conductors, Conductor, Overflow};
///
/// let (conductor, handle) = Conductor::spawn_inline(0_u32, 4, Overflow::Fail);
/// let _ = handle.tell(|n| *n += 1);
/// let mine = conductors().into_iter().find(|c| c.state == "u32" && c.mailbox.queued == 1);
/// assert!(mine.is_some_and(|c| !c.threaded && c.mailbox.capacity == 4));
/// drop(conductor);
/// ```
pub fn conductors() -> Vec<ConductorInfo> {
    let live: Vec<Arc<dyn Probe>> = lock(&LIST).iter().filter_map(Weak::upgrade).collect();
    // Read outside the list's lock: each reading takes its mailbox's lock.
    live.iter().map(|probe| probe.info()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_ends_leave_the_list_before_panics() {
        let end = |reason, lost| ConductorEnd {
            name: "x".into(),
            state: "u8",
            reason,
            lost,
        };
        let mut ends = vec![end(EndReason::Panicked, 0)];
        for n in 1..=ENDS_KEPT {
            keep_end(&mut ends, end(EndReason::Stopped, n));
        }
        assert_eq!(ends.len(), ENDS_KEPT);
        assert_eq!(ends[0].reason, EndReason::Panicked);
        assert_eq!(ends[1].lost, 2, "the oldest ordinary end left");
    }
}
