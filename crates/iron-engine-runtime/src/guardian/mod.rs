//! Central, application-wide cleanup guardian.
//!
//! Components clean up through their own `Drop` (the first safety factor).
//! The guardian is the second factor: it holds a record of every cleanup a
//! component registered with [`hold`], so when a component fails (panics) the
//! guardian runs whatever the failed component never got to release.
//!
//! The UI is single-threaded, so state is thread-local: one guardian per UI
//! thread. Nothing runs when nothing happens: no timers, no threads.
//!
//! On targets built with `panic = "abort"` (typically wasm32) [`guard`] cannot
//! catch a panic, the process aborts; leases still work.
//!
//! # Techniques and the platform signal that feeds each
//!
//! The crate has no platform code: hosts translate OS signals into calls.
//!
//! 1. **Owner hierarchy** ([`adopt`], [`forget_owner`]): releasing or failing a
//!    parent cascades to its descendants, children first. Fed by component
//!    tree teardown (window closed, screen popped, route left).
//! 2. **Orphan sweep** ([`liveness`], [`sweep_orphans`], [`orphans_possible`]):
//!    second factor for components that leak instead of panicking (an `Rc`
//!    cycle, `mem::forget`). The owner keeps a [`Liveness`]; when every
//!    `Liveness` of an owner is gone but leases remain, the sweep runs them.
//!    Hosts call it at frame end only when `orphans_possible()` is true, so an
//!    idle application pays nothing.
//! 3. **Deferred, budgeted release** ([`defer`], [`end_frame`],
//!    [`pending_deferred`]): big resources are queued and freed a few per
//!    frame to avoid jank. Fed by the frame loop (`RedrawRequested`,
//!    `requestAnimationFrame`, `CADisplayLink`, `Choreographer`).
//! 4. **Memory pressure and lifecycle** ([`register_cache`], [`register_purgeable`],
//!    [`memory_pressure`], [`app_phase`]): fed by Android `onTrimMemory`, iOS
//!    `didReceiveMemoryWarning` / `applicationDidEnterBackground`, web
//!    `visibilitychange` / `pagehide`, desktop low-memory notices and
//!    minimize events.
//! 5. **Diagnostics** ([`report`]): held leases per label, age of the oldest
//!    one in frames, queue length and running totals, to spot leaks.
//! 6. **Inventory of caches** ([`Cache`], [`caches`]): what every cache of the
//!    library holds, its limit and its hit ratio. A cache registers itself on
//!    first use, so a memory notice reaches all of them.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;

mod cache;
pub use cache::{caches, register_cache, Cache, CacheReport, CacheUsage};

const MAX_FAILURES: usize = 64;

/// Identifies the component that owns a set of cleanups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OwnerId(pub u64);

/// What the guardian recorded about one failure.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    /// The failed owner.
    pub owner: OwnerId,
    /// Label given to `guard` or `fail`.
    pub label: String,
    /// Panic message (plus messages of panicking cleanups).
    pub message: String,
    /// How many cleanups the guardian ran.
    pub cleanups_run: usize,
}

/// Identifies a failure observer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ObserverId(u64);

/// Memory pressure level reported by the host.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pressure {
    /// Free caches that are cheap to rebuild.
    Moderate,
    /// Free everything that can be rebuilt; the OS may kill the app.
    Critical,
}

/// Application lifecycle phase reported by the host.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppPhase {
    /// Visible and interactive.
    Foreground,
    /// Hidden or minimized.
    Background,
    /// About to be suspended or terminated.
    Suspending,
}

/// Identifies a registered purgeable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PurgeableId(u64);

/// Snapshot for leak diagnostics.
#[derive(Clone, Debug, PartialEq)]
pub struct GuardianReport {
    /// Held leases per label, sorted by label.
    pub held_by_label: Vec<(&'static str, usize)>,
    /// Frames since the oldest held lease was taken (`None` if none held).
    pub oldest_frame_age: Option<u64>,
    /// Deferred cleanups still queued.
    pub deferred: usize,
    /// Cleanups run by orphan sweeps so far.
    pub orphans_swept_total: u64,
    /// Failures recorded so far (not capped like the history).
    pub failures_total: u64,
    /// Bytes reported freed by caches and purgeables so far.
    pub purged_bytes_total: u64,
    /// Times memory was asked back so far ([`memory_pressure`]).
    pub purges_total: u64,
    /// Every registered cache and what it holds.
    pub caches: Vec<CacheReport>,
}

type Observer = Rc<dyn Fn(&Failure)>;
type Purge = Rc<dyn Fn(Pressure) -> usize>;

struct Entry {
    label: &'static str,
    frame: u64,
    cleanup: Box<dyn FnOnce()>,
}

#[derive(Default)]
struct State {
    next_slot: u64,
    next_observer: u64,
    slots: BTreeMap<(OwnerId, u64), Entry>,
    failures: Vec<Failure>,
    observers: Vec<(ObserverId, Observer)>,
    frame: u64,
    parents: BTreeMap<OwnerId, OwnerId>,
    live: BTreeMap<OwnerId, usize>,
    orphans_possible: bool,
    deferred: VecDeque<(OwnerId, Entry)>,
    next_purgeable: u64,
    purgeables: Vec<(PurgeableId, &'static str, Purge)>,
    phase: Option<AppPhase>,
    orphans_swept_total: u64,
    failures_total: u64,
    purged_bytes_total: u64,
    purges_total: u64,
}

iron_thread_store::thread_store! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Handle to one registered cleanup. Dropping it runs the cleanup once and
/// unregisters it.
#[derive(Debug)]
#[must_use = "dropping a Lease runs its cleanup immediately"]
pub struct Lease {
    owner: OwnerId,
    slot: u64,
}

impl Lease {
    /// The owner this lease belongs to.
    pub fn owner(&self) -> OwnerId {
        self.owner
    }

    /// Runs the cleanup now (same as dropping).
    pub fn release(self) {}

    /// Unregisters the cleanup WITHOUT running it.
    pub fn forget(self) {
        let entry = with(|s| s.slots.remove(&(self.owner, self.slot)));
        drop(entry);
        std::mem::forget(self);
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let entry = STATE
            .try_with(|s| s.borrow_mut().slots.remove(&(self.owner, self.slot)))
            .ok()
            .flatten();
        if let Some(entry) = entry {
            // The entry is already out of the guardian, so it cannot run twice.
            (entry.cleanup)();
        }
    }
}

/// Registers `cleanup` for `owner`. It runs when the lease is dropped, or
/// earlier if the owner fails.
pub fn hold(owner: OwnerId, label: &'static str, cleanup: impl FnOnce() + 'static) -> Lease {
    let slot = with(|s| {
        let slot = s.next_slot;
        s.next_slot += 1;
        let frame = s.frame;
        s.slots.insert(
            (owner, slot),
            Entry {
                label,
                frame,
                cleanup: Box::new(cleanup),
            },
        );
        slot
    });
    Lease { owner, slot }
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    crate::common::panic_text(payload)
        .unwrap_or("unknown panic")
        .to_owned()
}

fn collect_tree(s: &State, owner: OwnerId, out: &mut Vec<OwnerId>) {
    let children: Vec<OwnerId> = s
        .parents
        .iter()
        .filter(|(_, p)| **p == owner)
        .map(|(c, _)| *c)
        .collect();
    for c in children {
        if !out.contains(&c) {
            collect_tree(s, c, out);
        }
    }
    out.push(owner);
}

fn take_owner(s: &mut State, owner: OwnerId) -> Vec<Entry> {
    let keys: Vec<_> = s
        .slots
        .range((owner, 0)..=(owner, u64::MAX))
        .map(|(k, _)| *k)
        .collect();
    let mut out: Vec<Entry> = keys
        .into_iter()
        .filter_map(|k| s.slots.remove(&k))
        .collect();
    let mut rest = VecDeque::new();
    while let Some((o, e)) = s.deferred.pop_front() {
        if o == owner {
            out.push(e);
        } else {
            rest.push_back((o, e));
        }
    }
    s.deferred = rest;
    out
}

/// Runs every cleanup (held and deferred) of `owner` and its descendants,
/// children first, outside any borrow.
/// Returns (count run, messages of panicking cleanups).
fn run_owner(owner: OwnerId) -> (usize, Vec<String>) {
    let order = with(|s| {
        let mut v = Vec::new();
        collect_tree(s, owner, &mut v);
        v
    });
    let mut run = 0;
    let mut errors = Vec::new();
    for o in &order {
        loop {
            // Re-take each round: cleanups may hold new cleanups re-entrantly.
            let batch = with(|s| take_owner(s, *o));
            if batch.is_empty() {
                break;
            }
            for entry in batch {
                run += 1;
                if let Err(p) = catch_unwind(AssertUnwindSafe(entry.cleanup)) {
                    errors.push(panic_message(&*p));
                }
            }
        }
    }
    with(|s| {
        for o in &order {
            if *o != owner {
                s.parents.remove(o);
            }
        }
    });
    (run, errors)
}

fn record(owner: OwnerId, label: &str, mut message: String) -> Failure {
    let (cleanups_run, errors) = run_owner(owner);
    for e in &errors {
        message.push_str("; cleanup panicked: ");
        message.push_str(e);
    }
    let failure = Failure {
        owner,
        label: label.to_string(),
        message,
        cleanups_run,
    };
    let observers: Vec<Observer> = with(|s| {
        s.failures_total += 1;
        if s.failures.len() >= MAX_FAILURES {
            s.failures.remove(0);
        }
        s.failures.push(failure.clone());
        s.observers.iter().map(|(_, o)| Rc::clone(o)).collect()
    });
    for o in observers {
        // An observer must not break the guardian.
        let _ = catch_unwind(AssertUnwindSafe(|| o(&failure)));
    }
    failure
}

/// Runs `f`; on panic records a [`Failure`], runs every cleanup still held by
/// `owner` and its descendants, notifies observers and returns `Err`.
pub fn guard<T>(owner: OwnerId, label: &str, f: impl FnOnce() -> T) -> Result<T, Failure> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(v) => Ok(v),
        Err(p) => Err(record(owner, label, panic_message(&*p))),
    }
}

/// Second-factor sweep without a panic: runs all cleanups still held by
/// `owner` and its descendants, records a [`Failure`] with `message`, notifies
/// observers.
pub fn fail(owner: OwnerId, label: &str, message: impl Into<String>) -> Failure {
    record(owner, label, message.into())
}

/// Runs all cleanups (held and deferred) of `owner` and its descendants
/// quietly. Returns how many ran.
pub fn release_owner(owner: OwnerId) -> usize {
    run_owner(owner).0
}

/// Cleanups currently held by `owner` (not counting descendants or deferred).
pub fn held(owner: OwnerId) -> usize {
    with(|s| s.slots.range((owner, 0)..=(owner, u64::MAX)).count())
}

/// Cleanups currently held by everyone.
pub fn total_held() -> usize {
    with(|s| s.slots.len())
}

/// Failure history, the 64 most recent, oldest first.
pub fn failures() -> Vec<Failure> {
    with(|s| s.failures.clone())
}

/// Clears the failure history.
pub fn clear_failures() {
    with(|s| s.failures.clear());
}

/// Registers an observer called after each recorded failure.
pub fn on_failure(observer: impl Fn(&Failure) + 'static) -> ObserverId {
    with(|s| {
        let id = ObserverId(s.next_observer);
        s.next_observer += 1;
        s.observers.push((id, Rc::new(observer)));
        id
    })
}

/// Removes an observer. Returns whether it existed.
pub fn remove_observer(id: ObserverId) -> bool {
    with(|s| {
        let before = s.observers.len();
        s.observers.retain(|(i, _)| *i != id);
        s.observers.len() != before
    })
}

/// Makes `child` a descendant of `parent`: releasing or failing the parent
/// cascades to the child (children first). Returns `false` (and does nothing)
/// if that would create a cycle.
pub fn adopt(child: OwnerId, parent: OwnerId) -> bool {
    with(|s| {
        let mut v = Vec::new();
        collect_tree(s, child, &mut v);
        if v.contains(&parent) {
            return false;
        }
        s.parents.insert(child, parent);
        true
    })
}

/// Drops every hierarchy relation of `owner` (to its parent and to its
/// children) without running anything.
pub fn forget_owner(owner: OwnerId) {
    with(|s| {
        s.parents.remove(&owner);
        s.parents.retain(|_, p| *p != owner);
    });
}

/// Marker an owner keeps alive while it is alive. See [`liveness`].
#[derive(Debug)]
pub struct Liveness {
    owner: OwnerId,
}

impl Clone for Liveness {
    fn clone(&self) -> Self {
        liveness(self.owner)
    }
}

impl Liveness {
    /// The owner this marker belongs to.
    pub fn owner(&self) -> OwnerId {
        self.owner
    }
}

impl Drop for Liveness {
    fn drop(&mut self) {
        let _ = STATE.try_with(|s| {
            let mut s = s.borrow_mut();
            if let Some(n) = s.live.get_mut(&self.owner) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    s.orphans_possible = true;
                }
            }
        });
    }
}

/// Creates a liveness marker for `owner`. Once an owner has had one, its
/// leases are swept by [`sweep_orphans`] when all markers are dropped.
pub fn liveness(owner: OwnerId) -> Liveness {
    with(|s| *s.live.entry(owner).or_insert(0) += 1);
    Liveness { owner }
}

/// True when a [`Liveness`] was dropped since the last sweep.
pub fn orphans_possible() -> bool {
    with(|s| s.orphans_possible)
}

/// Runs the cleanups of owners whose [`Liveness`] markers are all dropped.
/// Records no [`Failure`]; counts in [`report`]. Returns cleanups run.
pub fn sweep_orphans() -> usize {
    let dead: Vec<OwnerId> = with(|s| {
        s.orphans_possible = false;
        let dead: Vec<OwnerId> = s
            .live
            .iter()
            .filter(|(_, n)| **n == 0)
            .map(|(o, _)| *o)
            .collect();
        for o in &dead {
            s.live.remove(o);
        }
        dead
    });
    let mut total = 0;
    for o in dead {
        total += run_owner(o).0;
    }
    with(|s| s.orphans_swept_total += total as u64);
    total
}

/// Queues `cleanup` to run later through [`end_frame`], or immediately when
/// the owner is released or fails, or on [`Pressure::Critical`].
pub fn defer(owner: OwnerId, label: &'static str, cleanup: impl FnOnce() + 'static) {
    with(|s| {
        let frame = s.frame;
        s.deferred.push_back((
            owner,
            Entry {
                label,
                frame,
                cleanup: Box::new(cleanup),
            },
        ));
    });
}

/// Ends a frame: advances the frame index and runs at most `budget` deferred
/// cleanups, oldest first. Returns how many ran.
pub fn end_frame(budget: usize) -> usize {
    let batch: Vec<Entry> = with(|s| {
        s.frame += 1;
        let n = budget.min(s.deferred.len());
        s.deferred.drain(..n).map(|(_, e)| e).collect()
    });
    let n = batch.len();
    for e in batch {
        let _ = catch_unwind(AssertUnwindSafe(e.cleanup));
    }
    n
}

/// Deferred cleanups still queued.
pub fn pending_deferred() -> usize {
    with(|s| s.deferred.len())
}

/// Registers something one component owns that can free memory on request;
/// `purge` returns the bytes it freed. A cache with one instance per thread or
/// per process uses [`register_cache`], which also reports what it holds.
pub fn register_purgeable(
    label: &'static str,
    purge: impl Fn(Pressure) -> usize + 'static,
) -> PurgeableId {
    with(|s| {
        let id = PurgeableId(s.next_purgeable);
        s.next_purgeable += 1;
        s.purgeables.push((id, label, Rc::new(purge)));
        id
    })
}

/// Removes a purgeable. Returns whether it existed.
pub fn unregister_purgeable(id: PurgeableId) -> bool {
    with(|s| {
        let before = s.purgeables.len();
        s.purgeables.retain(|(i, _, _)| *i != id);
        s.purgeables.len() != before
    })
}

/// Asks every cache and purgeable to free memory; returns total bytes freed.
/// [`Pressure::Critical`] also runs all deferred cleanups.
pub fn memory_pressure(level: Pressure) -> usize {
    let list: Vec<Purge> = with(|s| s.purgeables.iter().map(|(_, _, p)| Rc::clone(p)).collect());
    let mut total = cache::purge(level);
    for p in list {
        if let Ok(n) = catch_unwind(AssertUnwindSafe(|| p(level))) {
            total = total.saturating_add(n);
        }
    }
    if level == Pressure::Critical {
        let all: Vec<Entry> = with(|s| s.deferred.drain(..).map(|(_, e)| e).collect());
        for e in all {
            let _ = catch_unwind(AssertUnwindSafe(e.cleanup));
        }
    }
    with(|s| {
        s.purged_bytes_total += total as u64;
        s.purges_total += 1;
    });
    total
}

/// Reports a lifecycle change. `Background` acts as `Moderate` pressure and
/// `Suspending` as `Critical`. Returns bytes freed.
pub fn app_phase(phase: AppPhase) -> usize {
    with(|s| s.phase = Some(phase));
    match phase {
        AppPhase::Foreground => 0,
        AppPhase::Background => memory_pressure(Pressure::Moderate),
        AppPhase::Suspending => memory_pressure(Pressure::Critical),
    }
}

/// The last reported phase ([`AppPhase::Foreground`] before any report).
pub fn current_phase() -> AppPhase {
    with(|s| s.phase.unwrap_or(AppPhase::Foreground))
}

/// Snapshot of what is held, for leak hunting.
pub fn report() -> GuardianReport {
    // Outside the borrow: a cache may use the guardian while it answers.
    let caches = caches();
    with(|s| {
        let mut by: BTreeMap<&'static str, usize> = BTreeMap::new();
        for e in s.slots.values() {
            *by.entry(e.label).or_insert(0) += 1;
        }
        let oldest = s
            .slots
            .values()
            .map(|e| e.frame)
            .min()
            .map(|f| s.frame.saturating_sub(f));
        GuardianReport {
            held_by_label: by.into_iter().collect(),
            oldest_frame_age: oldest,
            deferred: s.deferred.len(),
            orphans_swept_total: s.orphans_swept_total,
            failures_total: s.failures_total,
            purged_bytes_total: s.purged_bytes_total,
            purges_total: s.purges_total,
            caches,
        }
    })
}
