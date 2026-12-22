//! The jobs running now in the executors: where each was written, for how
//! long it has run and, when its token was cancelled, for how long it has
//! gone on since. A job that never looks at its token shows here while it
//! runs, not only once it ends ([`cancellation_stats`](super::cancellation_stats)
//! counts it then).
//!
//! Closing the app uses [`wait_for_cancelled_jobs`]: the host cancels what
//! it owns, waits a bounded time for the cancelled jobs to return, and
//! reports the ones that did not, so a write cut in half by the end of the
//! process has a name.
use super::{lock, CancellationToken, TaskKind};
use std::cell::RefCell;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// One job running now ([`running_jobs`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningJob {
    /// The job's closure type, which names the function that started it.
    pub origin: &'static str,
    /// The executor it runs on.
    pub kind: TaskKind,
    /// How long it has run.
    pub running_for: Duration,
    /// How long ago its token was cancelled; `None` while it was not (or
    /// the job has no token).
    pub cancelled_for: Option<Duration>,
}

struct Entry {
    origin: &'static str,
    kind: TaskKind,
    started: Duration,
    token: Option<CancellationToken>,
}

/// The job of one worker thread (a stack: a job may run another inline).
#[derive(Default)]
struct Slot {
    jobs: Mutex<Vec<Entry>>,
}

/// Every worker thread that ran a job; dead threads drop out.
static SLOTS: Mutex<Vec<Weak<Slot>>> = Mutex::new(Vec::new());

iron_thread_store::thread_store! {
    static MINE: RefCell<Option<Arc<Slot>>> = const { RefCell::new(None) };
}

fn my_slot() -> Option<Arc<Slot>> {
    MINE.try_with(|mine| {
        let mut mine = mine.borrow_mut();
        if let Some(slot) = mine.as_ref() {
            return slot.clone();
        }
        let slot = Arc::new(Slot::default());
        let mut slots = lock(&SLOTS);
        slots.retain(|s| s.strong_count() > 0);
        slots.push(Arc::downgrade(&slot));
        *mine = Some(slot.clone());
        slot
    })
    .ok()
}

/// Marks a job as running on this thread until dropped.
pub(crate) struct Running(Option<Arc<Slot>>);

impl Running {
    pub(crate) fn start(
        origin: &'static str,
        kind: TaskKind,
        token: Option<&CancellationToken>,
    ) -> Self {
        let slot = my_slot();
        if let Some(slot) = &slot {
            lock(&slot.jobs).push(Entry {
                origin,
                kind,
                started: super::system_now(),
                token: token.cloned(),
            });
        }
        Self(slot)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(slot) = &self.0 {
            let _ = lock(&slot.jobs).pop();
        }
    }
}

/// Every job running now in the executors, the longest first.
/// ```
/// use iron_engine_runtime::conductor::{running_jobs, spawn_with, Traits};
/// use std::sync::mpsc;
/// use std::time::Duration;
///
/// let (started, seen) = mpsc::channel();
/// let (release, gate) = mpsc::channel::<()>();
/// let reply = spawn_with(Traits::io(), move || {
///     let _ = started.send(());
///     let _ = gate.recv();
/// }, || {})?;
/// seen.recv_timeout(Duration::from_secs(5))?;
/// assert!(running_jobs().iter().any(|job| job.origin.contains("rust_out")));
/// release.send(())?;
/// reply.recv_timeout(Duration::from_secs(5))?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn running_jobs() -> Vec<RunningJob> {
    let now = super::system_now();
    let slots: Vec<Arc<Slot>> = lock(&SLOTS).iter().filter_map(Weak::upgrade).collect();
    let mut jobs: Vec<RunningJob> = slots
        .iter()
        .flat_map(|slot| {
            lock(&slot.jobs)
                .iter()
                .map(|e| RunningJob {
                    origin: e.origin,
                    kind: e.kind,
                    running_for: now.saturating_sub(e.started),
                    cancelled_for: e.token.as_ref().and_then(CancellationToken::cancelled_for),
                })
                .collect::<Vec<_>>()
        })
        .collect();
    jobs.sort_by_key(|job| std::cmp::Reverse(job.running_for));
    jobs
}

/// Waits at most `limit` for every running job whose token was cancelled to
/// return, and answers the ones still running then (empty: all stopped).
/// Jobs that were not cancelled are not waited for. It blocks the calling
/// thread: the host calls it once, when the app closes.
pub fn wait_for_cancelled_jobs(limit: Duration) -> Vec<RunningJob> {
    let cancelled = || -> Vec<RunningJob> {
        running_jobs()
            .into_iter()
            .filter(|job| job.cancelled_for.is_some())
            .collect()
    };
    let start = super::system_now();
    loop {
        let late = cancelled();
        if late.is_empty() || super::system_now().saturating_sub(start) >= limit {
            return late;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::conductor::{spawn_with_token, Traits};
    use std::sync::mpsc;

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn a_job_that_ignores_its_cancel_is_named_until_it_returns() {
        let token = CancellationToken::new();
        let (started, seen) = mpsc::channel();
        let (release, gate) = mpsc::channel::<()>();
        let reply = spawn_with_token(
            Traits::io(),
            token.clone(),
            move || {
                let _ = started.send(());
                // Never looks at the token.
                let _ = gate.recv();
            },
            || {},
        )
        .unwrap();
        seen.recv_timeout(Duration::from_secs(5)).unwrap();
        token.cancel();
        // Other tests run at the same time: only this one's job counts.
        let mine = |jobs: Vec<RunningJob>| -> Vec<RunningJob> {
            jobs.into_iter()
                .filter(|job| job.origin.contains("running::tests"))
                .collect()
        };
        let late = mine(wait_for_cancelled_jobs(Duration::from_millis(30)));
        assert_eq!(late.len(), 1, "{late:?}");
        assert!(late[0].origin.contains("running::tests"), "{late:?}");
        assert!(late[0].cancelled_for.is_some());
        release.send(()).unwrap();
        reply.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(mine(wait_for_cancelled_jobs(Duration::from_secs(5))).is_empty());
        assert!(mine(running_jobs()).is_empty());
    }
}
