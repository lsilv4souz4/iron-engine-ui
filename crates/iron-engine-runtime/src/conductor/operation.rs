//! Operations: one piece of asynchronous work followed from the place that
//! started it to the writes it made on the UI thread.
//!
//! While a recording is on ([`set_recording`], turned on by the reactive
//! graph's causality recording), each job sent to an executor
//! ([`spawn_with`](crate::conductor::spawn_with) and every path built on it:
//! tokens, task scopes, task groups), each load and each delivery from
//! another thread is one operation: where it was started, the operation
//! that was running there (its parent: the user's input, or the job that
//! started this one), when its job began and ended on the worker, when its
//! answer was applied on the UI thread and how it ended.
//!
//! The current operation of a thread ([`current`]) travels with the work it
//! starts: a job runs with its operation current, and a job it posts to the
//! UI thread ([`MainHandle::post`](crate::conductor::MainHandle::post)) runs
//! with it too, so the writes the post makes are tagged with it.
//!
//! Off (the default), each call costs one atomic load and nothing is kept.

use crate::conductor::clock;
use std::cell::Cell;
use std::collections::VecDeque;
use std::panic::Location;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// Operations a recording keeps; older ones are dropped.
pub const CAPACITY: usize = 256;

/// One operation of a recording ([`operations`]). Times count from the
/// start of the record; compare them with each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OperationRecord {
    /// Its number (never reused in the process).
    pub id: u64,
    /// What it is: `"input"`, `"job"`, `"load"`, `"remote_write"`.
    pub kind: &'static str,
    /// More about it: for an input, the event (`"press"`, `"key"`...).
    pub detail: Option<&'static str>,
    /// Where it was started.
    pub origin: &'static Location<'static>,
    /// The operation that was current where this one started (0: none),
    /// such as the input whose handler started a load.
    pub parent: u64,
    /// The widget an input reached, as its id.
    pub widget: Option<u64>,
    /// When it was started.
    pub started: Duration,
    /// When a worker took its job.
    pub job_started: Option<Duration>,
    /// When the job returned.
    pub job_ended: Option<Duration>,
    /// When its answer was first applied on the UI thread.
    pub applied: Option<Duration>,
    /// How it ended (`"completed"`, `"panicked"`, `"cancelled"`,
    /// `"rejected"`, `"loaded"`, `"failed"`, `"timed_out"`, `"superseded"`,
    /// `"applied"`, `"dropped"`, `"handled"`); `None` while it runs.
    pub outcome: Option<&'static str>,
}

struct State {
    next: u64,
    epoch: Option<Duration>,
    /// Threads with a recording on (one in an app: the UI thread).
    active: usize,
    ring: VecDeque<OperationRecord>,
}

static RECORDING: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<State> = Mutex::new(State {
    next: 0,
    epoch: None,
    active: 0,
    ring: VecDeque::new(),
});

iron_thread_store::thread_store! {
    /// The operation whose work this thread runs now (0: none).
    static CURRENT: Cell<u64> = const { Cell::new(0) };
    /// An operation the next job sent from this thread belongs to, instead
    /// of one of its own ([`adopting`]).
    static ADOPT: Cell<u64> = const { Cell::new(0) };
}

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether some thread records operations.
#[inline]
pub fn is_recording() -> bool {
    RECORDING.load(Ordering::Acquire)
}

/// Follows the recording of a thread (`was_on`: it was already recording).
/// Gives the number of the last operation made so far: the ones of the
/// recording that starts come after it.
///
/// The record is one for the process, because workers write to it. It is
/// emptied when the first recording starts and when the last one ends.
pub fn set_recording(was_on: bool, on: bool) -> u64 {
    let mut st = state();
    match (was_on, on) {
        (false, true) => {
            st.active += 1;
            if st.active == 1 {
                st.ring.clear();
                st.epoch = Some(clock::now());
            }
        }
        (true, false) => {
            st.active = st.active.saturating_sub(1);
            if st.active == 0 {
                st.ring.clear();
                st.epoch = None;
            }
        }
        _ => {}
    }
    RECORDING.store(st.active > 0, Ordering::Release);
    st.next
}

/// The operation current on this thread (0: none, or no recording).
#[inline]
pub fn current() -> u64 {
    if !is_recording() {
        return 0;
    }
    CURRENT.try_with(Cell::get).unwrap_or(0)
}

/// Makes `id` current on this thread and gives back the one there was.
pub fn set_current(id: u64) -> u64 {
    CURRENT.try_with(|c| c.replace(id)).unwrap_or(0)
}

/// Runs `f` with `id` current on this thread (nothing changes for 0).
#[inline]
pub fn with_current<R>(id: u64, f: impl FnOnce() -> R) -> R {
    if id == 0 {
        return f();
    }
    let before = set_current(id);
    let result = f();
    set_current(before);
    result
}

/// A new operation, when a recording is on (0 otherwise). Its parent is the
/// operation current on this thread.
#[inline]
pub fn begin(kind: &'static str, origin: &'static Location<'static>) -> u64 {
    if !is_recording() {
        return 0;
    }
    begin_with(kind, None, origin)
}

/// Runs `f`, in which the first job sent to an executor is the work of
/// operation `id` instead of an operation of its own: a load that runs as
/// one job is followed once, with the job's times.
pub fn adopting<R>(id: u64, f: impl FnOnce() -> R) -> R {
    if id == 0 {
        return f();
    }
    let before = ADOPT.try_with(|c| c.replace(id)).unwrap_or(0);
    let result = f();
    let _ = ADOPT.try_with(|c| c.set(before));
    result
}

/// The operation of a job being sent: the adopted one (not owned: its
/// owner ends it) or a new `"job"` operation (owned).
#[track_caller]
pub(crate) fn begin_job() -> (u64, bool) {
    if !is_recording() {
        return (0, false);
    }
    match ADOPT.try_with(|c| c.replace(0)).unwrap_or(0) {
        0 => (begin("job", Location::caller()), true),
        adopted => (adopted, false),
    }
}

/// [`begin`] with a detail (for an input, the event).
pub fn begin_with(
    kind: &'static str,
    detail: Option<&'static str>,
    origin: &'static Location<'static>,
) -> u64 {
    if !is_recording() {
        return 0;
    }
    let parent = current();
    let mut st = state();
    let Some(epoch) = st.epoch else {
        return 0;
    };
    st.next += 1;
    let id = st.next;
    if st.ring.len() >= CAPACITY {
        st.ring.pop_front();
    }
    st.ring.push_back(OperationRecord {
        id,
        kind,
        detail,
        origin,
        parent,
        widget: None,
        started: clock::now().saturating_sub(epoch),
        job_started: None,
        job_ended: None,
        applied: None,
        outcome: None,
    });
    id
}

fn with(id: u64, change: impl FnOnce(&mut OperationRecord, Duration)) {
    if id == 0 {
        return;
    }
    let mut st = state();
    let Some(epoch) = st.epoch else {
        return;
    };
    let now = clock::now().saturating_sub(epoch);
    if let Some(record) = st.ring.iter_mut().rev().find(|r| r.id == id) {
        change(record, now);
    }
}

/// A worker took the operation's job.
pub fn job_started(id: u64) {
    with(id, |record, now| record.job_started = Some(now));
}

/// The operation's job returned.
pub fn job_ended(id: u64) {
    with(id, |record, now| record.job_ended = Some(now));
}

/// The operation's answer is being applied on the UI thread; the first time
/// stays.
pub fn applied(id: u64) {
    with(id, |record, now| {
        record.applied.get_or_insert(now);
    });
}

/// How the operation ended; the first answer stays.
pub fn end(id: u64, outcome: &'static str) {
    with(id, |record, _| {
        record.outcome.get_or_insert(outcome);
    });
}

/// The widget the current input reached (the first one stays).
pub fn note_widget(widget: u64) {
    let id = current();
    with(id, |record, _| {
        record.widget.get_or_insert(widget);
    });
}

/// The number of the last operation started (0: none yet, or no recording).
pub fn last() -> u64 {
    if !is_recording() {
        return 0;
    }
    state().ring.back().map_or(0, |op| op.id)
}

/// The operations started after the one numbered `after`, oldest first
/// (empty without a recording); at most the last [`CAPACITY`] of the
/// process.
pub fn operations(after: u64) -> Vec<OperationRecord> {
    state()
        .ring
        .iter()
        .filter(|op| op.id > after)
        .copied()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_operation_is_current_by_default() {
        assert_eq!(current(), 0);
    }

    #[test]
    fn an_operation_started_inside_another_names_it_as_parent() {
        let after = set_recording(false, true);
        let input = begin_with("input", Some("press"), Location::caller());
        let job = with_current(input, || begin("job", Location::caller()));
        note_widget(9); // no operation current here: ignored
        with_current(input, || note_widget(7));
        applied(job);
        applied(job);
        end(job, "completed");
        end(job, "panicked");
        let ops = operations(after);
        set_recording(true, false);
        let job = ops.iter().find(|op| op.id == job);
        assert_eq!(job.map(|op| op.parent), Some(input));
        assert_eq!(job.and_then(|op| op.outcome), Some("completed"));
        let input = ops.iter().find(|op| op.id == input);
        assert_eq!(input.and_then(|op| op.widget), Some(7));
        assert_eq!(input.and_then(|op| op.detail), Some("press"));
    }
}
