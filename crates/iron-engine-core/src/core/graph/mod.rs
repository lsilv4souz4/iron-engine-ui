//! Fine-grained reactive graph.
//!
//! `Signal<T>` holds state, `Computed<T>` derives values and `Effect` runs side
//! effects. Reading a signal or computed inside a computed or effect records
//! the dependency automatically; nothing is declared by hand. Updates use the
//! push-pull algorithm popularized by Reactively and Leptos:
//!
//! 1. `set` marks direct observers *dirty* and everything further downstream
//!    *check* (maybe dirty). Nothing is recomputed yet.
//! 2. Reading a computed brings it up to date: a *check* node asks its sources
//!    first and recomputes only if one of them really changed. Each computed
//!    runs at most once per change, and a "diamond" never sees a mix of old
//!    and new values (no glitches).
//! 3. Effects that became dirty run when the outermost [`batch`] ends, or right
//!    after the write when no batch is open.
//!
//! Handles are `Copy` keys into a per-thread arena: no `Rc<RefCell>` per
//! signal, no reference cycles. The arena belongs to the UI thread; workers
//! send messages to it instead of touching signals. Nodes are
//! freed when the [`Scope`] that created them is dropped; nodes created outside
//! any scope live until the thread ends, like global state.
//!
//! The engine is unified on this `Signal<T>` (the old `Rc`-based
//! `reactive::Signal`, `create_signal` and `GraphSignal` are gone). Lifetime is owned, not counted:
//! every node belongs to the [`Owner`] current at creation. Widgets reach the
//! graph through [`crate::core::prop::Prop`]. Named signals
//! ([`Signal::named`]) can be snapshotted and restored ([`snapshot_named`],
//! [`restore_named`]): the base of state-preserving hot reload.
//!
//! ## Cycles
//!
//! A computed that (transitively) reads itself yields `None` for the inner read
//! instead of recursing, and an effect that keeps re-triggering itself is cut
//! after [`MAX_EFFECT_RERUNS`] runs inside one flush. Both are counted in
//! [`stats`] (`cycles`) so tests and diagnostics can see them.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::panic::Location;
use std::rc::Rc;

mod collections;
mod context;
#[cfg(feature = "inspector")]
mod inspect;
mod store;
mod watch;
pub use collections::{Changes, ListPatch, ListSignal, MapPatch, MapSignal, CHANGE_LOG_CAPACITY};
pub use context::{provide_context, use_context, with_context};
#[cfg(feature = "inspector")]
#[cfg(feature = "inspector")]
pub use inspect::{
    causality, causality_report, inspect, note_frame, set_causality, CausalEvent, CausalLink,
    CausalityReport, GraphInspection, NodeInfo, NodeKind, OwnerInfo, TracedNode,
};
pub use watch::{watch, watch_immediate, Selector};

pub use crate::core::hot_state::{
    capture_state, register_slot, restore_state, StateCodec, StateSnapshot,
};

/// Most times one effect may re-run inside a single flush before it is cut as a cycle.
pub const MAX_EFFECT_RERUNS: u32 = 100;

/// Most computeds evaluated inside one another (a computed whose
/// first read pulls a chain of computeds never read before). A 1 MB stack
/// (the Windows main thread, wasm) holds about 500 levels in debug builds.
/// Deeper, the evaluation stops there and the outermost read finishes it in
/// further passes, each starting from where the last one stopped with a fresh
/// stack: the value read is exact and the stack stays bounded.
/// Each pass is counted in [`stats`]`().depth_cuts`; reading each computed
/// once as it is created keeps chains shallow and avoids the extra passes.
pub const MAX_COMPUTE_DEPTH: usize = 256;

/// A place in the caller's code (`#[track_caller]`).
type Here = &'static Location<'static>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    index: u32,
    generation: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Clean,
    Check,
    Dirty,
}

/// Recomputes a computed from its previous cell.
type Compute = Rc<dyn Fn(Option<&Slot>) -> Recomputed>;

/// What a recompute did with the value.
enum Recomputed {
    /// Written into the previous cell (or the new value dropped when
    /// equal): no cell is allocated per recompute.
    InPlace {
        /// Whether the value changed.
        changed: bool,
    },
    /// A first value, or a cell that was busy (read while recomputing).
    New(Slot),
}
type Run = Rc<dyn Fn()>;
/// Value cell of a node: an `Rc<RefCell<T>>` with `T` erased. Shared (`Rc`)
/// so reads never move the value out of the node: re-entrant reads work, a
/// panicking closure cannot lose the value, and replaced values are dropped
/// by the caller after the runtime borrow ends. The value sits right
/// in the cell (it was a `Box<dyn Any>` inside the `RefCell`: one indirection
/// and, for every recomputed value, one allocation less).
type Slot = Rc<dyn Any>;

#[cfg_attr(feature = "inspector", track_caller)]
fn new_slot<T: 'static>(value: T) -> Slot {
    Rc::new(RefCell::new(value))
}

/// The typed cell of `slot` (`None` if `T` is not its type).
fn cell<T: 'static>(slot: &Slot) -> Option<&RefCell<T>> {
    <dyn Any>::downcast_ref::<RefCell<T>>(&**slot)
}

/// Runs `f` on the value of `slot` without holding any runtime borrow.
/// `None` when the type differs or the slot is being mutated right now.
fn read_slot<T: 'static, R>(slot: &Slot, f: impl FnOnce(&T) -> R) -> Option<R> {
    let value = cell::<T>(slot)?.try_borrow().ok()?;
    Some(f(&value))
}

enum Kind {
    Signal,
    Computed(Compute),
    /// The effect owns what its run creates (`owner`, rebuilt before
    /// each run) and runs after effects of a shallower `depth`. Boxed so the
    /// variant does not grow every node (long chains of computeds
    /// walk less memory).
    Effect(Box<EffectData>),
}

struct EffectData {
    run: Run,
    /// Created the first time a run creates something (an effect
    /// that only reads costs no owner).
    owner: Option<OwnerRef>,
    /// The owner current when the effect was created: parent of `owner`,
    /// and where context lookups start while `owner` does not exist.
    parent: Option<std::rc::Weak<RefCell<OwnerData>>>,
    depth: u32,
}

/// One level of the current-owner stack.
#[derive(Clone)]
enum ScopeEntry {
    /// An owner made current by [`Owner::run`] (or a materialized effect owner).
    Owner(OwnerRef),
    /// A running effect whose owner is created on first use.
    Effect(Key),
}

impl Runtime {
    /// The current owner, created now if it is a running effect's (nodes,
    /// cleanups and contexts are about to be put in it). `None` at the root.
    fn current_owner(&mut self) -> Option<OwnerRef> {
        let key = match self.scopes.last()? {
            ScopeEntry::Owner(owner) => return Some(owner.clone()),
            ScopeEntry::Effect(key) => *key,
        };
        let node = self.node_mut(key)?;
        let Kind::Effect(effect) = &mut node.kind else {
            return None;
        };
        let owner = match &effect.owner {
            Some(owner) => owner.clone(),
            None => {
                let mut data = OwnerData::default();
                data.parent = effect.parent.clone();
                data.depth = effect.depth;
                let owner = Rc::new(RefCell::new(data));
                effect.owner = Some(owner.clone());
                owner
            }
        };
        if let Some(top) = self.scopes.last_mut() {
            *top = ScopeEntry::Owner(owner.clone());
        }
        Some(owner)
    }
    /// Where a context lookup starts: the current owner if it exists, else
    /// the parent of the running effect (never creates an owner).
    fn lookup_start(&self) -> Option<OwnerRef> {
        match self.scopes.last()? {
            ScopeEntry::Owner(owner) => Some(owner.clone()),
            ScopeEntry::Effect(key) => match &self.node(*key)?.kind {
                Kind::Effect(effect) => match &effect.owner {
                    Some(owner) => Some(owner.clone()),
                    None => effect.parent.as_ref().and_then(std::rc::Weak::upgrade),
                },
                _ => None,
            },
        }
    }
}

struct Node {
    generation: u32,
    kind: Kind,
    value: Option<Slot>,
    state: State,
    /// Sources in the order the last run read them. While the node re-runs,
    /// `sources[..cursor]` are the reads of this run and the rest are the
    /// previous run's, still linked (the positional reuse of
    /// alien-signals' `link`, where a re-run that reads the same sources in
    /// the same order compares one key per read and allocates nothing).
    sources: Vec<Key>,
    /// Reads of the current run (`sources.len()` outside a run).
    cursor: u32,
    observers: Vec<Key>,
    /// Synchronous change listeners of a signal (`subscribe`); freed with the
    /// node. Shared and rebuilt on (un)subscribe, so a write copies one
    /// `Rc` instead of allocating a list; `None` when there are none.
    listeners: Option<ListenerList>,
    /// Stable name of a [`Signal::named`] signal (hot-reload snapshot key).
    name: Option<Rc<str>>,
    /// Where the node was created, for diagnostics.
    created: &'static Location<'static>,
    /// Runs of this effect in the flush numbered `flush_epoch`
    /// (replaces a map of run counts allocated per flush).
    flush_epoch: u32,
    flush_runs: u32,
}

type Listener = Rc<dyn Fn()>;
type ListenerList = Rc<[(u64, Listener)]>;

/// Type-erased codec of one named signal, for [`snapshot_named`]/[`restore_named`].
struct NamedEntry {
    key: Key,
    /// Encodes the slot (`RefCell<T>`).
    encode: fn(&dyn Any) -> Option<String>,
    /// Decodes a saved text into the slot, if there is one.
    restore: fn(Option<&dyn Any>, &str) -> Restored,
}

#[derive(Default)]
struct Runtime {
    nodes: Vec<Option<Node>>,
    generations: Vec<u32>,
    free: Vec<u32>,
    /// Node currently being evaluated; reads register as its sources.
    observer: Option<Key>,
    /// Open owners, innermost last; new nodes are registered in it.
    scopes: Vec<ScopeEntry>,
    batch_depth: u32,
    pending_effects: EffectQueue,
    flushing: bool,
    /// Number of the current (or last) flush, for `Node::flush_runs`.
    flush_epoch: u32,
    /// Computeds being evaluated right now, innermost last (cycle detection).
    computing: Vec<Key>,
    /// Computeds whose first evaluation was cut at
    /// [`MAX_COMPUTE_DEPTH`]; the outermost read evaluates them afterwards
    /// with a fresh stack ([`settle_deep_cuts`]).
    deep_cuts: Vec<Key>,
    /// Scratch stack of [`Runtime::mark_downstream`], kept for its capacity.
    mark_stack: Vec<(Key, usize)>,
    /// Scratch stack of [`update_if_necessary`] (check node, next
    /// source), kept for its capacity. A nested walk (user code reading a
    /// stale computed) takes an empty one.
    check_stack: Vec<(Key, usize)>,
    stats: GraphStats,
    next_listener: u64,
    /// Live named signals by name.
    named: std::collections::HashMap<Rc<str>, NamedEntry>,
    /// Restored values whose signal does not exist yet; [`Signal::named`] takes them.
    pending_restore: std::collections::HashMap<String, String>,
    /// Names of named signals that held a secret ([`Signal::mark_secret`]).
    /// Kept by name, so a signal created again by a rebuild stays secret.
    secret_names: std::collections::HashSet<Rc<str>>,
    /// Root owners ([`Scope::new`]), for [`inspect`]. Weak: an owner dies
    /// with its last handle; dead entries go when the list doubles.
    #[cfg(feature = "inspector")]
    roots: Vec<std::rc::Weak<RefCell<OwnerData>>>,
    #[cfg(feature = "inspector")]
    roots_compact_at: usize,
    /// The causality recording, while [`set_causality`] is on.
    #[cfg(feature = "inspector")]
    trace: Option<Box<inspect::Trace>>,
}

/// Work done by the reactive runtime of this thread, for count-based tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GraphStats {
    /// Closures of computeds that actually ran.
    pub computed_runs: u64,
    /// Effect bodies that actually ran.
    pub effect_runs: u64,
    /// Cycles cut (self-reading computed, runaway effect).
    pub cycles: u64,
    /// Nodes that could not be freed because the runtime was busy (a dispose
    /// attempted while the runtime borrow was held). They leak until the thread
    /// ends; also a `debug_assert!` failure in debug builds.
    pub dispose_failures: u64,
    /// Reads or writes through a handle whose node was already disposed
    /// (its owner dropped). They are no-ops / return defaults; see [`Signal`].
    pub dead_accesses: u64,
    /// [`on_cleanup`] calls made with no current owner (the callback can
    /// never run and was dropped).
    pub orphan_cleanups: u64,
    /// Reads or updates of a signal from inside its own
    /// [`update`](Signal::update) closure. The read gives the default and the
    /// nested update is skipped; debug builds print where, once per place.
    pub reentrant_accesses: u64,
    /// Computed reads cut at [`MAX_COMPUTE_DEPTH`].
    pub depth_cuts: u64,
    /// Writes that reached an observer or listener (`set`, `update`,
    /// `notify`). Writes nobody depends on are not counted.
    pub writes: u64,
    /// Nanoseconds spent running effects (flushes), measured only
    /// while [`set_timing`] is on. The reactive cost of a frame.
    pub flush_ns: u64,
}

impl GraphStats {
    /// Field-wise difference between two snapshots.
    pub fn since(self, earlier: Self) -> Self {
        Self {
            computed_runs: self.computed_runs.saturating_sub(earlier.computed_runs),
            effect_runs: self.effect_runs.saturating_sub(earlier.effect_runs),
            cycles: self.cycles.saturating_sub(earlier.cycles),
            dispose_failures: self
                .dispose_failures
                .saturating_sub(earlier.dispose_failures),
            dead_accesses: self.dead_accesses.saturating_sub(earlier.dead_accesses),
            orphan_cleanups: self.orphan_cleanups.saturating_sub(earlier.orphan_cleanups),
            reentrant_accesses: self
                .reentrant_accesses
                .saturating_sub(earlier.reentrant_accesses),
            depth_cuts: self.depth_cuts.saturating_sub(earlier.depth_cuts),
            writes: self.writes.saturating_sub(earlier.writes),
            flush_ns: self.flush_ns.saturating_sub(earlier.flush_ns),
        }
    }
}

/// Snapshot of this thread's graph counters.
pub fn stats() -> GraphStats {
    let mut stats = with_rt(|rt| rt.stats);
    stats.dispose_failures = DISPOSE_FAILURES.with(Cell::get);
    stats.dead_accesses = DEAD_ACCESSES.with(Cell::get);
    stats.reentrant_accesses = REENTRANT_ACCESSES.with(Cell::get);
    stats
}

/// Records an access through a disposed handle (defined behaviour: the write
/// is ignored, the read returns `None`/the default). Debug builds print one
/// diagnostic per thread.
fn note_dead_access() {
    let first = DEAD_ACCESSES
        .try_with(|c| {
            c.set(c.get() + 1);
            c.get() == 1
        })
        .unwrap_or(false);
    if cfg!(debug_assertions) && first {
        eprintln!(
            "iron_engine_core::graph: signal used after its Owner was disposed \
             (read gives the default, write is ignored; see stats().dead_accesses)"
        );
    }
}

/// Records a dispose that could not run because the runtime was borrowed.
fn note_dispose_failure() {
    let _ = DISPOSE_FAILURES.try_with(|c| c.set(c.get() + 1));
    debug_assert!(
        std::thread::panicking(),
        "graph node dropped while the runtime was busy: it leaks"
    );
}

/// Restores `batch_depth`, the observer, scopes and flags even when user code panics.
struct Restore<F: FnMut()>(F);
impl<F: FnMut()> Drop for Restore<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

/// Whether the graph of this thread can be used right now: `false` while
/// the thread's storage is being torn down and while the runtime is in the
/// middle of an operation. A destructor asks before it writes to a signal,
/// since it may run at either moment.
pub fn is_reachable() -> bool {
    RUNTIME
        .try_with(|rt| rt.try_borrow_mut().is_ok())
        .unwrap_or(false)
}

/// True while a computed or effect is evaluating, i.e. reads would be tracked.
pub fn is_tracking() -> bool {
    RUNTIME
        .try_with(|rt| {
            rt.try_borrow()
                .map(|r| r.observer.is_some())
                .unwrap_or(false)
        })
        .unwrap_or(false)
}

iron_thread_store::thread_store! {
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::default());
    static DISPOSE_FAILURES: Cell<u64> = const { Cell::new(0) };
    static DEAD_ACCESSES: Cell<u64> = const { Cell::new(0) };
    static REENTRANT_ACCESSES: Cell<u64> = const { Cell::new(0) };
    /// Measure the time of each flush ([`set_timing`]).
    static TIMING: Cell<bool> = const { Cell::new(false) };
    /// Places already reported by a debug diagnostic (one line per place).
    static WARNED: RefCell<Vec<(usize, &'static str)>> = const { RefCell::new(Vec::new()) };
    /// Debug builds: the `update` closures open now, innermost last.
    static UPDATING: RefCell<Vec<(Key, &'static Location<'static>)>> = const { RefCell::new(Vec::new()) };
}

/// Turns on (or off) timing of the effect flushes of this thread,
/// summed in [`stats`]`().flush_ns`. Off by default: it reads the clock twice
/// per flush. The host turns it on when frame diagnostics are attached.
pub fn set_timing(on: bool) {
    let _ = TIMING.try_with(|t| t.set(on));
}

/// Whether [`set_timing`] is on for this thread.
pub fn timing() -> bool {
    TIMING.try_with(Cell::get).unwrap_or(false)
}

/// Prints `message()` once per (`at`, `what`) in debug builds.
fn warn_once(at: &'static Location<'static>, what: &'static str, message: impl FnOnce() -> String) {
    if !cfg!(debug_assertions) {
        return;
    }
    let first = WARNED
        .try_with(|w| {
            let mut w = w.borrow_mut();
            let id = (std::ptr::from_ref(at) as usize, what);
            let first = !w.contains(&id);
            if first {
                w.push(id);
            }
            first
        })
        .unwrap_or(false);
    if first {
        eprintln!("iron_engine_core::graph: {}", message());
    }
}

/// Where `key` was created, for a diagnostic (`None` once it is gone).
#[cold]
fn created_at(key: Key) -> Option<&'static Location<'static>> {
    RUNTIME
        .try_with(|rt| {
            rt.try_borrow()
                .ok()
                .and_then(|r| r.node(key).map(|n| n.created))
        })
        .ok()
        .flatten()
}

/// A read (`what` = "read") or update of `key` from inside its own
/// `update` closure, at `at`. Counted; debug builds say where, once per place.
#[cold]
#[inline(never)]
fn note_reentrant(key: Key, at: &'static Location<'static>, what: &'static str) {
    let _ = REENTRANT_ACCESSES.try_with(|c| c.set(c.get() + 1));
    warn_once(at, what, || {
        let open = UPDATING
            .try_with(|u| {
                u.borrow()
                    .iter()
                    .rev()
                    .find(|(k, _)| *k == key)
                    .map(|(_, at)| *at)
            })
            .ok()
            .flatten();
        let created = created_at(key).map_or_else(String::new, |c| format!(" (created at {c})"));
        let open = open.map_or_else(String::new, |o| format!(", whose update is open at {o}"));
        let outcome = if what == "read" {
            "the read gives the default"
        } else {
            "the nested update is skipped"
        };
        format!(
            "{what} at {at} of a signal{created}{open}: {outcome} \
             (see stats().reentrant_accesses)"
        )
    });
}

#[inline]
fn with_rt<R>(f: impl FnOnce(&mut Runtime) -> R) -> R {
    RUNTIME.with(|rt| f(&mut rt.borrow_mut()))
}

impl Runtime {
    #[inline]
    fn node(&self, key: Key) -> Option<&Node> {
        self.nodes
            .get(key.index as usize)
            .and_then(Option::as_ref)
            .filter(|n| n.generation == key.generation)
    }
    #[inline]
    fn node_mut(&mut self, key: Key) -> Option<&mut Node> {
        self.nodes
            .get_mut(key.index as usize)
            .and_then(Option::as_mut)
            .filter(|n| n.generation == key.generation)
    }
    fn insert(&mut self, kind: Kind, value: Option<Slot>, state: State, at: Here) -> Key {
        self.insert_in(kind, value, state, true, at)
    }
    fn insert_in(
        &mut self,
        kind: Kind,
        value: Option<Slot>,
        state: State,
        scoped: bool,
        created: Here,
    ) -> Key {
        let index = match self.free.pop() {
            Some(index) => index,
            None => {
                self.nodes.push(None);
                self.generations.push(0);
                (self.nodes.len() - 1) as u32
            }
        };
        let generation = self.generations.get(index as usize).copied().unwrap_or(0);
        if let Some(entry) = self.nodes.get_mut(index as usize) {
            *entry = Some(Node {
                generation,
                kind,
                value,
                state,
                sources: Vec::new(),
                cursor: 0,
                observers: Vec::new(),
                listeners: None,
                name: None,
                created,
                flush_epoch: 0,
                flush_runs: 0,
            });
        }
        let key = Key { index, generation };
        if scoped {
            if let Some(owner) = self.current_owner() {
                owner.borrow_mut().nodes.push(key);
            }
        }
        key
    }
    /// Unlinks `key` and returns the node, so the caller drops it (with the
    /// user closures and values inside) after the runtime borrow is released.
    fn remove(&mut self, key: Key) -> Option<Node> {
        let node = self.node(key)?;
        let (sources, observers) = (node.sources.clone(), node.observers.clone());
        for source in sources {
            if let Some(s) = self.node_mut(source) {
                s.observers.retain(|k| *k != key);
            }
        }
        for observer in observers {
            if let Some(o) = self.node_mut(observer) {
                o.sources.retain(|k| *k != key);
            }
        }
        let slot = key.index as usize;
        let removed = self.nodes.get_mut(slot).and_then(|n| n.take());
        if let Some(generation) = self.generations.get_mut(slot) {
            *generation = generation.wrapping_add(1);
        }
        self.free.push(key.index);
        self.pending_effects.remove(key);
        if let Some(name) = removed.as_ref().and_then(|n| n.name.as_ref()) {
            if self.named.get(name).is_some_and(|e| e.key == key) {
                self.named.remove(name);
            }
        }
        removed
    }
    /// Records that the current observer read `source`.
    #[inline]
    fn track(&mut self, source: Key) {
        let Some(observer) = self.observer else {
            return;
        };
        if observer == source {
            self.stats.cycles += 1;
            return;
        }
        let Some(o) = self.node_mut(observer) else {
            return;
        };
        let at = o.cursor as usize;
        // Common case: the same source as at this position in the
        // previous run. It is still linked; only the cursor moves.
        if o.sources.get(at) == Some(&source) {
            o.cursor += 1;
            return;
        }
        // Read twice in this run.
        if o.sources
            .get(..at)
            .is_some_and(|read| read.contains(&source))
        {
            return;
        }
        // Read by the previous run at another position: still linked, moved
        // to the cursor.
        if let Some(found) = o
            .sources
            .get(at..)
            .and_then(|rest| rest.iter().position(|k| *k == source))
        {
            o.sources.swap(at, at + found);
            o.cursor += 1;
            return;
        }
        // A new dependency (the source must be alive to be linked).
        if self.node(source).is_none() {
            return;
        }
        if let Some(o) = self.node_mut(observer) {
            o.sources.push(source);
            let last = o.sources.len() - 1;
            o.sources.swap(at, last);
            o.cursor += 1;
        }
        if let Some(s) = self.node_mut(source) {
            if !s.observers.contains(&observer) {
                s.observers.push(observer);
            }
        }
    }
    /// Marks direct observers dirty and the rest downstream as check.
    ///
    /// Iterative depth-first walk with an explicit stack of `(node, next
    /// observer index)` (like alien-signals' `propagate`): same visiting order
    /// as the old recursion, so effects queue in the same order, but a long
    /// chain no longer grows the thread stack. Observer lists cannot change
    /// during the walk (no user code runs), so they are read in place.
    fn mark_downstream(&mut self, key: Key, direct: State) {
        // When every direct observer is an effect there is nothing below
        // to walk: mark and queue them in order, without the stack (the walk
        // would visit them in the same order, one level deep).
        let all_effects = self.node(key).is_some_and(|n| {
            n.observers.iter().all(|o| {
                self.node(*o)
                    .is_some_and(|o| matches!(o.kind, Kind::Effect(_)))
            })
        });
        if all_effects {
            let count = self.node(key).map_or(0, |n| n.observers.len());
            for index in 0..count {
                let Some(observer) = self.node(key).and_then(|n| n.observers.get(index).copied())
                else {
                    break;
                };
                let Some(node) = self.node_mut(observer) else {
                    continue;
                };
                let previous = node.state;
                if direct == State::Dirty || previous == State::Clean {
                    node.state = if direct == State::Dirty {
                        State::Dirty
                    } else {
                        State::Check
                    };
                }
                if previous == State::Clean {
                    if let Kind::Effect(ref effect) = node.kind {
                        let depth = effect.depth;
                        self.pending_effects.push(depth, observer);
                    }
                }
            }
            return;
        }
        let mut stack = std::mem::take(&mut self.mark_stack);
        stack.clear();
        stack.push((key, 0));
        while let Some(top) = stack.last_mut() {
            let (current, index) = *top;
            top.1 += 1;
            let Some(observer) = self
                .node(current)
                .and_then(|n| n.observers.get(index).copied())
            else {
                stack.pop();
                continue;
            };
            // Only the first level gets `direct`; deeper levels are check.
            let direct = if stack.len() == 1 {
                direct
            } else {
                State::Check
            };
            let Some(node) = self.node_mut(observer) else {
                continue;
            };
            let previous = node.state;
            if direct == State::Dirty || previous == State::Clean {
                node.state = if direct == State::Dirty {
                    State::Dirty
                } else {
                    State::Check
                };
            }
            let effect_depth = match node.kind {
                Kind::Effect(ref effect) => Some(effect.depth),
                _ => None,
            };
            if previous == State::Clean {
                if let Some(depth) = effect_depth {
                    self.pending_effects.push(depth, observer);
                } else {
                    stack.push((observer, 0));
                }
            }
        }
        self.mark_stack = stack;
    }
}

impl Runtime {
    /// Ends a re-run of `key`: unlinks the previous sources it did not read
    /// again (the ones after the cursor, like alien-signals' `purgeDeps`).
    #[inline]
    fn finish_sources(&mut self, key: Key) {
        let Some(node) = self.node_mut(key) else {
            return;
        };
        let read = node.cursor as usize;
        // Common case: the run read the same sources again. Nothing to unlink.
        if read >= node.sources.len() {
            node.cursor = node.sources.len() as u32;
            return;
        }
        let stale = node.sources.split_off(read);
        for source in stale {
            if let Some(s) = self.node_mut(source) {
                s.observers.retain(|k| *k != key);
            }
        }
    }
}

/// Brings `key` up to date. Returns without holding the runtime borrow while
/// user code runs, so computations may read other signals.
///
/// A *check* node asks its sources in order and stops at the first one whose
/// recompute made it dirty. The walk keeps an explicit stack of check nodes
/// (like alien-signals' `checkDirty`) instead of recursing per link, so a long
/// chain of computeds does not grow the thread stack. Order of recomputes is
/// the same as the old recursion.
fn update_if_necessary(key: Key) {
    // Frames read the node's sources by position, like alien-signals'
    // `checkDirty` walks its links, instead of copying the list per check
    // node; the stack is a scratch vector kept in the runtime. A check node
    // does not re-run while its sources are asked (it would be dirty and the
    // walk stops there), so its list does not change under the walk.
    let mut stack = with_rt(|rt| std::mem::take(&mut rt.check_stack));
    stack.clear();
    let mut visit = Some(key);
    loop {
        if let Some(key) = visit.take() {
            match with_rt(|rt| rt.node(key).map(|n| n.state)) {
                Some(State::Check) => stack.push((key, 0)),
                Some(State::Dirty) => recompute(key),
                _ => {}
            }
        }
        let Some(frame) = stack.last_mut() else {
            break;
        };
        // One access: whether a source made this node dirty, else the next
        // source to ask.
        let current = frame.0;
        let next = with_rt(|rt| {
            let n = rt.node(current)?;
            if n.state == State::Dirty {
                return None;
            }
            n.sources.get(frame.1).copied()
        });
        if let Some(source) = next {
            frame.1 += 1;
            visit = Some(source);
            continue;
        }
        // All sources asked (or one made this node dirty): settle it.
        stack.pop();
        let dirty = with_rt(|rt| {
            rt.node_mut(current).is_some_and(|n| {
                if n.state == State::Check {
                    n.state = State::Clean;
                }
                n.state == State::Dirty
            })
        });
        if dirty {
            recompute(current);
        }
    }
    with_rt(|rt| {
        if rt.check_stack.capacity() < stack.capacity() {
            rt.check_stack = stack;
        }
    });
}

/// Re-runs a computed or effect with fresh dependency tracking.
fn recompute(key: Key) {
    // What the previous run of an effect created (nodes, child
    // owners, cleanups) is disposed before the next run. Checked in the same
    // runtime borrow as the run itself, so an effect that creates nothing
    // pays no extra borrow.
    enum Prep<J> {
        Cleanup(OwnerRef),
        Ready(Option<J>),
    }
    let job = loop {
        let step = with_rt(|rt| {
            if let Some(Kind::Effect(effect)) = rt.node(key).map(|n| &n.kind) {
                if let Some(owner) = effect.owner.as_ref().filter(|o| !o.borrow().is_empty()) {
                    return Prep::Cleanup(owner.clone());
                }
            }
            Prep::Ready(prepare_run(rt, key))
        });
        match step {
            Prep::Cleanup(owner) => dispose_owner(&owner),
            Prep::Ready(job) => break job,
        }
    };
    run_prepared(key, job);
}

/// A prepared run and the observer to restore after it.
type PreparedRun = (Job, Option<Key>);

/// What runs, as a two-case enum (it was three options, about twice
/// the size, moved through every recompute).
enum Job {
    /// A computed, with its previous cell.
    Compute(Compute, Option<Slot>),
    Effect(Run),
}

#[inline]
fn prepare_run(rt: &mut Runtime, key: Key) -> Option<PreparedRun> {
    {
        // Old sources stay linked; the ones this run does not read again are
        // unlinked afterwards by `finish_sources`.
        let node = rt.node_mut(key)?;
        // The previous sources stay in place and linked; the reads of this
        // run are compared with them position by position (`track`).
        node.cursor = 0;
        node.state = State::Clean;
        let job = match &node.kind {
            Kind::Computed(f) => Job::Compute(f.clone(), node.value.clone()),
            Kind::Effect(effect) => Job::Effect(effect.run.clone()),
            Kind::Signal => return None,
        };
        #[cfg(feature = "inspector")]
        if rt.trace.is_some() {
            rt.trace_run(key);
        }
        let previous = rt.observer.replace(key);
        match job {
            Job::Compute(..) => {
                rt.computing.push(key);
                rt.stats.computed_runs += 1;
            }
            Job::Effect(_) => {
                // What the run creates belongs to the effect's owner, made on
                // first use.
                rt.scopes.push(ScopeEntry::Effect(key));
                rt.stats.effect_runs += 1;
            }
        }
        Some((job, previous))
    }
}

#[inline]
fn run_prepared(key: Key, job: Option<PreparedRun>) {
    let Some((job, previous)) = job else {
        return;
    };
    // Restores observer/computing/owner even if the user closure panics. On
    // the normal path of a computed the borrow that stores the value does it
    // (one borrow less per recompute) and disarms the guard.
    let is_compute = matches!(job, Job::Compute(..));
    let is_effect = !is_compute;
    let armed = Cell::new(true);
    let end = move |rt: &mut Runtime| {
        rt.observer = previous;
        rt.finish_sources(key);
        if is_compute {
            rt.computing.pop();
        }
        if is_effect {
            rt.scopes.pop();
            #[cfg(feature = "inspector")]
            if rt.trace.is_some() {
                rt.trace_end(key, None);
            }
        }
    };
    let guard = Restore(|| {
        if armed.get() {
            let _ = RUNTIME.try_with(|rt| {
                if let Ok(mut rt) = rt.try_borrow_mut() {
                    end(&mut rt);
                }
            });
        }
    });
    if let Job::Compute(compute, old) = job {
        let (value, changed) = match compute(old.as_ref()) {
            Recomputed::InPlace { changed } => (None, changed),
            Recomputed::New(slot) => (Some(slot), true),
        };
        let replaced = with_rt(|rt| {
            let replaced = value.and_then(|v| rt.node_mut(key).and_then(|n| n.value.replace(v)));
            #[cfg(feature = "inspector")]
            if rt.trace.is_some() {
                rt.trace_end(key, Some(changed));
            }
            if changed {
                // Observers already marked check become dirty for real. By
                // index: no copy of the list.
                let count = rt.node(key).map_or(0, |n| n.observers.len());
                for index in 0..count {
                    let Some(observer) = rt.node(key).and_then(|n| n.observers.get(index).copied())
                    else {
                        break;
                    };
                    if let Some(o) = rt.node_mut(observer) {
                        o.state = State::Dirty;
                    }
                }
            }
            // The observer is restored before the old value drops, which
            // happens outside the runtime borrow and outside tracking.
            end(rt);
            armed.set(false);
            replaced
        });
        drop(guard);
        drop(replaced);
        drop(old);
    } else if let Job::Effect(run) = job {
        run();
        drop(guard);
    }
}

fn flush_effects() {
    if with_rt(Runtime::start_flush) {
        drain_effects();
    }
}

impl Runtime {
    /// Opens a flush unless one is running or a batch is open. True when the
    /// caller must drain ([`drain_effects`]).
    #[inline]
    fn start_flush(&mut self) -> bool {
        if self.flushing || self.batch_depth > 0 {
            return false;
        }
        self.flushing = true;
        self.flush_epoch = self.flush_epoch.wrapping_add(1);
        true
    }
}

/// What the flush does with the next queued effect.
enum Next {
    Done,
    Skip,
    Run(Key, Option<PreparedRun>),
    Cleanup(OwnerRef, Key),
    Check(Key),
}

/// Runs the queued effects of a flush opened by [`Runtime::start_flush`].
fn drain_effects() {
    // The flush's time, only while timing is on.
    let started = timing().then(crate::time::Instant::now);
    let _timed = Restore(|| {
        if let Some(started) = started {
            let ns = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
            let _ = RUNTIME.try_with(|rt| {
                if let Ok(mut rt) = rt.try_borrow_mut() {
                    rt.stats.flush_ns = rt.stats.flush_ns.saturating_add(ns);
                }
            });
        }
    });
    // `flushing` is restored even if an effect panics; on the normal path the
    // borrow that finds the queue empty closes it (one borrow less).
    let open = Cell::new(true);
    let _flushing = Restore(|| {
        if open.get() {
            let _ = RUNTIME.try_with(|rt| {
                if let Ok(mut rt) = rt.try_borrow_mut() {
                    rt.flushing = false;
                }
            });
        }
    });
    // Effects may write signals; keep draining until nothing is pending.
    // An effect that keeps re-queueing itself is a cycle: cut it. One
    // runtime borrow pops the effect, counts its runs in the node and,
    // for a dirty effect, prepares its run.
    loop {
        let next = with_rt(|rt| {
            let Some(effect) = rt.pending_effects.pop() else {
                rt.flushing = false;
                open.set(false);
                return Next::Done;
            };
            let epoch = rt.flush_epoch;
            let Some(node) = rt.node_mut(effect) else {
                return Next::Skip;
            };
            if node.flush_epoch != epoch {
                node.flush_epoch = epoch;
                node.flush_runs = 0;
            }
            node.flush_runs += 1;
            if node.flush_runs > MAX_EFFECT_RERUNS {
                node.state = State::Clean;
                rt.stats.cycles += 1;
                return Next::Skip;
            }
            match node.state {
                State::Clean => Next::Skip,
                State::Check => Next::Check(effect),
                State::Dirty => {
                    if let Kind::Effect(data) = &node.kind {
                        if let Some(owner) = data.owner.as_ref().filter(|o| !o.borrow().is_empty())
                        {
                            return Next::Cleanup(owner.clone(), effect);
                        }
                    }
                    Next::Run(effect, prepare_run(rt, effect))
                }
            }
        });
        match next {
            Next::Done => break,
            Next::Skip => {}
            Next::Run(key, job) => run_prepared(key, job),
            Next::Cleanup(owner, key) => {
                dispose_owner(&owner);
                recompute(key);
            }
            Next::Check(key) => update_if_necessary(key),
        }
    }
}

/// Groups writes: effects run once, after the outermost batch closes.
/// If `f` panics the batch depth is still restored (pending effects run on
/// the next write).
/// ```
/// use iron_engine_core::core::graph::{batch, Computed, Signal};
///
/// let a = Signal::new(1_i32);
/// let b = Signal::new(2_i32);
/// let soma = Computed::new(move || a.get() + b.get());
/// batch(|| {
///     a.set(10);
///     b.set(20);
/// });
/// assert_eq!(soma.try_get(), Some(30));
/// ```
pub fn batch<R>(f: impl FnOnce() -> R) -> R {
    with_rt(|rt| rt.batch_depth += 1);
    let guard = Restore(|| {
        let _ = RUNTIME.try_with(|rt| {
            if let Ok(mut rt) = rt.try_borrow_mut() {
                rt.batch_depth = rt.batch_depth.saturating_sub(1);
            }
        });
    });
    let result = f();
    drop(guard);
    flush_effects();
    result
}

/// Runs `f` without recording reads as dependencies of the current observer.
pub fn untrack<R>(f: impl FnOnce() -> R) -> R {
    let previous = with_rt(|rt| rt.observer.take());
    let _guard = Restore(|| {
        let _ = RUNTIME.try_with(|rt| {
            if let Ok(mut rt) = rt.try_borrow_mut() {
                rt.observer = previous;
            }
        });
    });
    f()
}

/// Mutable reactive state, the one `Signal<T>` of the engine. `Copy`: pass it
/// into closures freely.
///
/// * Reading inside a [`Computed`]/[`Effect`] records the dependency.
/// * [`set`](Self::set)/[`update`](Self::update) always notify;
///   [`set_if_changed`](Self::set_if_changed) is silent on equal values.
/// * [`subscribe`](Self::subscribe) listeners run synchronously after a write.
///
/// **Lifetime.** The node belongs to the [`Owner`] current when it was created
/// (see [`Owner::run`] and [`Signal::new_in`]) and is freed when that owner is
/// dropped. Created with no owner it is a root signal: it lives until
/// [`dispose`](Self::dispose) or the end of the thread (application state).
///
/// **Use after dispose** is defined and never panics: reads return `None`
/// ([`try_get`](Self::try_get)) or `T::default()` ([`get`](Self::get)),
/// writes and subscriptions are ignored, and the access is counted in
/// [`stats`]`().dead_accesses` (debug builds print one diagnostic).
/// ```
/// use iron_engine_core::core::graph::{Computed, Signal};
///
/// let contador = Signal::new(1_i32);
/// let dobro = Computed::new(move || contador.get() * 2);
/// assert_eq!(dobro.get(), 2);
/// contador.set(4);
/// assert_eq!(dobro.get(), 8);
/// ```
pub struct Signal<T> {
    key: Key,
    /// `fn() -> T`: no `T` is owned, so the handle is `Send`/`Sync` (a plain id
    /// for closures that the conductor runs back on the UI thread). The key
    /// only means something on the UI thread whose arena created it.
    _marker: PhantomData<fn() -> T>,
}
impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Signal<T> {}
impl<T> PartialEq for Signal<T> {
    /// Same node (not same value).
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}
impl<T> Eq for Signal<T> {}
impl<T> std::hash::Hash for Signal<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key.hash(state);
    }
}
impl<T> std::fmt::Debug for Signal<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Signal").field("key", &self.key).finish()
    }
}

/// Marks observers of `key`, runs its listeners, then flushes effects.
fn notify_key(key: Key) {
    let notice = with_rt(|rt| rt.mark_written(key));
    deliver(key, notice);
}

/// After a write: the listeners to call, and how the effects go — `Some(true)`
/// when this write opened the flush (drain it), `Some(false)` when effects
/// are pending but a flush or batch is open, `None` when nothing is pending.
type Notice = (Option<ListenerList>, Option<bool>);

impl Runtime {
    #[inline]
    fn mark_written(&mut self, key: Key) -> Notice {
        let Some(node) = self.node(key) else {
            return (None, None);
        };
        // A write nobody observes or listens to marks nothing.
        if node.observers.is_empty() && node.listeners.is_none() {
            return (None, None);
        }
        let listeners = node.listeners.clone();
        self.stats.writes += 1;
        #[cfg(feature = "inspector")]
        if self.trace.is_some() {
            self.trace_write(key, listeners.as_ref().map_or(0, |l| l.len()));
        }
        self.mark_downstream(key, State::Dirty);
        let effects = if self.pending_effects.is_empty() {
            None
        } else if listeners.is_none() {
            // No listener runs first, so the flush opens in this same
            // borrow (listeners must run before the effects otherwise).
            Some(self.start_flush())
        } else {
            Some(false)
        };
        (listeners, effects)
    }
}

/// Runs the listeners of a write (untracked), then the pending effects.
fn deliver(key: Key, (listeners, effects): Notice) {
    if effects == Some(true) {
        drain_effects();
        return;
    }
    if let Some(listeners) = listeners {
        let several = listeners.len() > 1;
        untrack(|| {
            for (id, listener) in listeners.iter() {
                // A preceding callback may have disposed a later subscription.
                let active = !several
                    || with_rt(|rt| {
                        rt.node(key).is_some_and(|n| {
                            n.listeners
                                .as_ref()
                                .is_some_and(|l| l.iter().any(|(i, _)| i == id))
                        })
                    });
                if active {
                    listener();
                }
            }
        });
    }
    // Fast path: a write nobody depends on costs no flush. A listener's own
    // writes flush by themselves (no flush is open while it runs).
    if effects.is_some() {
        flush_effects();
    }
}

impl<T: 'static> Signal<T> {
    /// Creates a signal holding `value`, owned by the current [`Owner`] (a
    /// root signal when none is current).
    #[track_caller]
    pub fn new(value: T) -> Self {
        let at = Location::caller();
        let key = with_rt(|rt| rt.insert(Kind::Signal, Some(new_slot(value)), State::Clean, at));
        Self::from_key(key)
    }
    /// Creates a signal owned by `owner`, whatever owner is current.
    #[track_caller]
    pub fn new_in(owner: &Owner, value: T) -> Self {
        let at = Location::caller();
        owner.run(|| {
            let key =
                with_rt(|rt| rt.insert(Kind::Signal, Some(new_slot(value)), State::Clean, at));
            Self::from_key(key)
        })
    }
    /// A signal that belongs to no [`Owner`], even when created inside one. It
    /// lives until [`dispose`](Self::dispose) or the end of the thread; use it
    /// for state with a lifetime of its own (a shared controller).
    #[track_caller]
    pub fn new_unscoped(value: T) -> Self {
        let at = Location::caller();
        let key = with_rt(|rt| {
            rt.insert_in(Kind::Signal, Some(new_slot(value)), State::Clean, false, at)
        });
        Self::from_key(key)
    }
    fn from_key(key: Key) -> Self {
        Self {
            key,
            _marker: PhantomData,
        }
    }
    /// Raw key, for handles that cross threads ([`RemoteSignal`](crate::core::conductor::RemoteSignal)).
    pub(crate) fn raw(&self) -> (u32, u32) {
        (self.key.index, self.key.generation)
    }
    /// Rebuilds a handle from [`raw`](Self::raw) on the thread that owns it.
    pub(crate) fn from_raw((index, generation): (u32, u32)) -> Self {
        Self::from_key(Key { index, generation })
    }
    /// Stable identity of the node (distinct for every live or dead node).
    pub fn id(&self) -> u64 {
        (u64::from(self.key.generation) << 32) | u64::from(self.key.index)
    }
    /// Frees the node now. Every copy of the handle becomes dead.
    pub fn dispose(self) {
        dispose_key(self.key);
    }
    /// Whether the signal is still alive in its graph.
    pub fn is_alive(&self) -> bool {
        with_rt(|rt| rt.node(self.key).is_some())
    }
    /// Reads by reference and records the dependency. `None` when the signal
    /// was disposed (counted as a dead access) or is being changed by its own
    /// [`update`](Self::update) closure right now (counted as a re-entrant
    /// access; debug builds say where). [`read`](Self::read) tells the two
    /// apart.
    #[track_caller]
    pub fn try_with<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.read_at(Location::caller(), f).ok()
    }
    /// Like [`try_with`](Self::try_with), with the reason of a
    /// failure: [`SignalError::Disposed`] or [`SignalError::Busy`] (read
    /// from inside the signal's own `update`).
    #[track_caller]
    pub fn read<R>(&self, f: impl FnOnce(&T) -> R) -> Result<R, SignalError> {
        self.read_at(Location::caller(), f)
    }
    fn read_at<R>(&self, at: Here, f: impl FnOnce(&T) -> R) -> Result<R, SignalError> {
        self.read_impl(at, true, f)
    }
    /// One runtime borrow: track (when asked) and take the value's cell.
    fn read_impl<R>(
        &self,
        at: Here,
        tracked: bool,
        f: impl FnOnce(&T) -> R,
    ) -> Result<R, SignalError> {
        let key = self.key;
        let slot = with_rt(|rt| {
            if tracked {
                rt.track(key);
            }
            rt.node(key).and_then(|n| n.value.clone())
        });
        let Some(slot) = slot else {
            note_dead_access();
            return Err(SignalError::Disposed);
        };
        let Some(cell) = cell::<T>(&slot) else {
            return Err(SignalError::Disposed);
        };
        let Ok(value) = cell.try_borrow() else {
            note_reentrant(key, at, "read");
            return Err(SignalError::Busy);
        };
        Ok(f(&value))
    }
    /// Re-entrant: `a.with(|x| a.with(..))` sees the value both times. A
    /// disposed signal, or a read from inside its own
    /// [`update`](Self::update) closure, yields `R::default()`.
    #[track_caller]
    pub fn with<R: Default>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.read_at(Location::caller(), f).unwrap_or_default()
    }
    /// Replaces the value and notifies dependents and listeners (even when
    /// equal; see [`set_if_changed`](Self::set_if_changed)). The value is
    /// written in place (no allocation); the old one is dropped after the
    /// notifications, outside any runtime borrow.
    pub fn set(&self, value: T) {
        let key = self.key;
        // One runtime borrow: write in place, mark, collect listeners. No user
        // code runs inside it; the old value drops after the notifications.
        let written = with_rt(|rt| {
            let slot = cell::<T>(rt.node(key)?.value.as_ref()?)?;
            let (old, value) = match slot.try_borrow_mut() {
                Ok(mut current) => (Some(std::mem::replace(&mut *current, value)), None),
                Err(_) => (None, Some(value)),
            };
            // Written while being read (re-entrant): swap in a new cell.
            let replaced =
                value.and_then(|v| rt.node_mut(key).and_then(|n| n.value.replace(new_slot(v))));
            Some((old, replaced, rt.mark_written(key)))
        });
        let Some((old, replaced, notice)) = written else {
            note_dead_access();
            return;
        };
        deliver(key, notice);
        drop(old);
        drop(replaced);
    }
    /// Changes the value in place and notifies dependents. The value stays in
    /// the node while `f` runs, so a panic in `f` does not lose it. Inside
    /// `f` the signal is busy: reading it gives the default and updating it
    /// again is skipped (both counted, see [`read`](Self::read)).
    #[track_caller]
    pub fn update(&self, f: impl FnOnce(&mut T)) {
        let _ = self.write_at(Location::caller(), f);
    }
    /// Like [`update`](Self::update), with the reason of a failure:
    /// [`SignalError::Disposed`], or [`SignalError::Busy`] when called from
    /// inside the signal's own `update` (nothing changes then).
    #[track_caller]
    pub fn write(&self, f: impl FnOnce(&mut T)) -> Result<(), SignalError> {
        self.write_at(Location::caller(), f)
    }
    fn write_at(&self, at: Here, f: impl FnOnce(&mut T)) -> Result<(), SignalError> {
        let key = self.key;
        let Some(slot) = with_rt(|rt| rt.node(key).and_then(|n| n.value.clone())) else {
            note_dead_access();
            return Err(SignalError::Disposed);
        };
        {
            let Some(cell) = cell::<T>(&slot) else {
                return Err(SignalError::Disposed);
            };
            let Ok(mut value) = cell.try_borrow_mut() else {
                // Re-entrant: nothing safe to mutate.
                note_reentrant(key, at, "update");
                return Err(SignalError::Busy);
            };
            {
                let inner: &mut T = &mut value;
                let open = cfg!(debug_assertions)
                    && UPDATING
                        .try_with(|u| u.borrow_mut().push((key, at)))
                        .is_ok();
                let _close = Restore(|| {
                    if open {
                        let _ = UPDATING.try_with(|u| u.borrow_mut().pop());
                    }
                });
                f(inner);
            }
        }
        drop(slot);
        notify_key(key);
        Ok(())
    }
    /// Notifies dependents and listeners without changing the value.
    pub fn notify(&self) {
        if self.is_alive() {
            notify_key(self.key);
        } else {
            note_dead_access();
        }
    }
    /// Registers `callback`, run synchronously after every write. It lives as
    /// long as the signal; prefer [`subscribe_disposable`](Self::subscribe_disposable)
    /// for listeners owned by a widget.
    pub fn subscribe(&self, callback: impl Fn() + 'static) {
        let _ = self.add_listener(Rc::new(callback));
    }
    /// Registers `callback` until the returned subscription is dropped.
    pub fn subscribe_disposable(&self, callback: impl Fn() + 'static) -> DisposableSubscription {
        DisposableSubscription {
            target: self
                .add_listener(Rc::new(callback))
                .map(|id| (self.key, id)),
            guard: None,
        }
    }
    fn add_listener(&self, listener: Listener) -> Option<u64> {
        let key = self.key;
        let added = with_rt(|rt| {
            rt.next_listener += 1;
            let id = rt.next_listener;
            let node = rt.node_mut(key)?;
            let mut list = node
                .listeners
                .as_deref()
                .map(<[_]>::to_vec)
                .unwrap_or_default();
            list.push((id, listener));
            node.listeners = Some(list.into());
            Some(id)
        });
        if added.is_none() {
            note_dead_access();
        }
        added
    }
    /// Number of listeners registered with `subscribe*`.
    pub fn listener_count(&self) -> usize {
        with_rt(|rt| {
            rt.node(self.key)
                .and_then(|n| n.listeners.as_ref())
                .map_or(0, |l| l.len())
        })
    }
    /// The stable name given by [`Signal::named`], if any.
    pub fn name(&self) -> Option<String> {
        with_rt(|rt| {
            rt.node(self.key)
                .and_then(|n| n.name.as_deref().map(str::to_owned))
        })
    }
}

impl<T: Clone + 'static> Signal<T> {
    /// Clone of the current value (tracked); `None` if the signal was disposed.
    #[track_caller]
    pub fn try_get(&self) -> Option<T> {
        self.read_at(Location::caller(), T::clone).ok()
    }
    /// Clone of the current value, not recorded as a dependency.
    #[track_caller]
    pub fn try_get_untracked(&self) -> Option<T> {
        self.read_impl(Location::caller(), false, T::clone).ok()
    }
}

impl<T: Clone + Default + 'static> Signal<T> {
    /// Clone of the current value (tracked); `T::default()` if disposed.
    #[track_caller]
    pub fn get(&self) -> T {
        self.read_at(Location::caller(), T::clone)
            .unwrap_or_default()
    }
    /// Like [`get`](Self::get) without recording a dependency.
    #[track_caller]
    pub fn get_untracked(&self) -> T {
        self.read_impl(Location::caller(), false, T::clone)
            .unwrap_or_default()
    }
}

impl<T: 'static> Signal<T> {
    /// Writes `value` and notifies only when `same(current, value)`
    /// is false. True when it wrote. For values whose `==` is not the
    /// equality wanted: `f32` with `NaN`, or comparing only part of a value.
    /// ```
    /// use iron_engine_core::core::graph::Signal;
    ///
    /// let level = Signal::new(f32::NAN);
    /// let bits = |a: &f32, b: &f32| a.to_bits() == b.to_bits();
    /// assert!(!level.set_with(f32::NAN, bits), "NaN == NaN by bits");
    /// assert!(level.set_with(1.0, bits));
    /// ```
    pub fn set_with(&self, value: T, same: impl FnOnce(&T, &T) -> bool) -> bool {
        let unchanged = untrack(|| self.try_with(|old| same(old, &value))).unwrap_or(true);
        if !unchanged {
            self.set(value);
        }
        !unchanged
    }
}

impl<T: PartialEq + 'static> Signal<T> {
    /// Writes and notifies only if the value changed. True when it did.
    pub fn set_if_changed(&self, value: T) -> bool {
        self.set_with(value, |a, b| a == b)
    }
}

/// Why a checked access ([`Signal::read`], [`Signal::write`],
/// [`Computed::read`]) did not happen. None of them panics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SignalError {
    /// The node was disposed (its owner was dropped).
    Disposed,
    /// The signal is being changed by its own `update` closure right now.
    Busy,
    /// The computed is reading itself, or is nested deeper than
    /// [`MAX_COMPUTE_DEPTH`].
    Cycle,
}

impl std::fmt::Display for SignalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SignalError::Disposed => "the signal was disposed",
            SignalError::Busy => "the signal is being updated by its own update closure",
            SignalError::Cycle => "the computed reads itself or is nested too deep",
        })
    }
}

impl std::error::Error for SignalError {}

impl<T: StateCodec + 'static> Signal<T> {
    /// A signal with a stable `name`, included in [`snapshot_named`] and set
    /// by [`restore_named`]: the base of state-preserving hot reload
    /// (iron-dev). If a restore left a value pending for `name`, the signal
    /// starts with it instead of `value`. Names are unique per thread: a newer
    /// signal with the same name takes the name over.
    /// ```
    /// use iron_engine_core::core::graph::{restore_named, snapshot_named, Owner, Signal};
    ///
    /// let snap = {
    ///     let owner = Owner::new();
    ///     let count = Signal::new_in(&owner, 0_i32);
    ///     let named = owner.run(|| Signal::named("demo.count", 0_i32));
    ///     named.set(7);
    ///     let _ = count;
    ///     snapshot_named()
    /// }; // owner dropped: the old UI is gone
    /// restore_named(&snap); // value kept until the signal is created again
    /// let again = Signal::named("demo.count", 0_i32);
    /// assert_eq!(again.get(), 7);
    /// ```
    #[track_caller]
    pub fn named(name: impl Into<String>, value: T) -> Self {
        let name: String = name.into();
        let pending = with_rt(|rt| rt.pending_restore.remove(&name));
        let value = pending.and_then(|text| T::decode(&text)).unwrap_or(value);
        let signal = Self::new(value);
        let key = signal.key;
        let name: Rc<str> = Rc::from(name);
        with_rt(|rt| {
            if let Some(node) = rt.node_mut(key) {
                node.name = Some(name.clone());
            }
            rt.named.insert(
                name,
                NamedEntry {
                    key,
                    encode: encode_any::<T>,
                    restore: restore_any::<T>,
                },
            );
        });
        signal
    }
}

impl<T: 'static> Signal<T> {
    /// Marks the signal as holding a secret (a password, a token): its value
    /// never leaves the app through a state capture made for a tool or an
    /// agent ([`capture_public_state`](crate::core::hot_state::capture_public_state)), and the name stays secret for a
    /// signal created again with it. A password field marks the signal it
    /// writes to by itself. Only named signals are captured, so for any
    /// other signal this does nothing.
    pub fn mark_secret(&self) {
        let key = self.key;
        with_rt(|rt| {
            if let Some(name) = rt.node(key).and_then(|n| n.name.clone()) {
                if !rt.secret_names.contains(&name) {
                    rt.secret_names.insert(name);
                }
            }
        });
    }
}

/// Whether the named signal `name` was marked with [`Signal::mark_secret`].
pub fn is_secret_named(name: &str) -> bool {
    with_rt(|rt| rt.secret_names.contains(name))
}

/// Encodes the value of a slot (`RefCell<T>`); `None` while it is mutated.
fn encode_any<T: StateCodec + 'static>(slot: &dyn Any) -> Option<String> {
    let cell = slot.downcast_ref::<RefCell<T>>()?;
    let value = cell.try_borrow().ok()?;
    Some(value.encode())
}

/// Outcome of writing a saved text into a named signal's slot.
enum Restored {
    /// The text does not decode as the signal's type.
    Mismatch,
    /// Decoded, but the signal is gone or being mutated: nothing written.
    Skipped,
    /// Written; the old value, dropped by the caller.
    Done(Box<dyn Any>),
}

fn restore_any<T: StateCodec + 'static>(slot: Option<&dyn Any>, text: &str) -> Restored {
    let Some(value) = T::decode(text) else {
        return Restored::Mismatch;
    };
    let Some(cell) = slot.and_then(|s| s.downcast_ref::<RefCell<T>>()) else {
        return Restored::Skipped;
    };
    match cell.try_borrow_mut() {
        Ok(mut current) => Restored::Done(Box::new(std::mem::replace(&mut *current, value))),
        Err(_) => Restored::Skipped,
    }
}

/// Values of every live [`Signal::named`] signal of this thread, encoded with
/// [`StateCodec`]. Sorted by name.
pub fn snapshot_named() -> StateSnapshot {
    type Encode = fn(&dyn Any) -> Option<String>;
    let items: Vec<(Rc<str>, Slot, Encode)> = with_rt(|rt| {
        let mut items = Vec::new();
        for (name, entry) in &rt.named {
            if let Some(slot) = rt.node(entry.key).and_then(|n| n.value.clone()) {
                items.push((name.clone(), slot, entry.encode));
            }
        }
        items
    });
    let mut snapshot = StateSnapshot::default();
    for (name, slot, encode) in items {
        if let Some(text) = encode(&*slot) {
            snapshot.insert(name.to_string(), text);
        }
    }
    snapshot
}

/// The values the next [`Signal::named`] of each name in `snapshot` starts
/// from, whether or not a live signal has the name now: a view about to be
/// rebuilt (new widgets, new signals) keeps its state. Live signals are left
/// as they are; an entry stays until a signal of its name is created.
pub fn restore_named_on_rebuild(snapshot: &StateSnapshot) {
    with_rt(|rt| {
        for (name, text) in snapshot.entries() {
            rt.pending_restore.insert(name.clone(), text.clone());
        }
    });
}

/// Writes `snapshot` back into the named signals (one batch: effects run once).
/// Entries without a live signal stay pending and are taken by the next
/// [`Signal::named`] with that name; entries that fail to decode (the type
/// changed) are skipped and reported.
pub fn restore_named(snapshot: &StateSnapshot) -> RestoreReport {
    let mut report = RestoreReport::default();
    batch(|| {
        for (name, text) in snapshot.entries() {
            let found = with_rt(|rt| {
                rt.named.get(name.as_str()).map(|e| {
                    let slot = rt.node(e.key).and_then(|n| n.value.clone());
                    (e.key, e.restore, slot)
                })
            });
            let Some((key, restore, slot)) = found else {
                with_rt(|rt| rt.pending_restore.insert(name.clone(), text.clone()));
                report.pending += 1;
                continue;
            };
            match restore(slot.as_deref(), text) {
                Restored::Mismatch => report.mismatched.push(name.clone()),
                Restored::Skipped => {}
                Restored::Done(old) => {
                    drop(slot);
                    report.restored += 1;
                    notify_key(key);
                    drop(old);
                }
            }
        }
    });
    report
}

/// Drops values left pending by [`restore_named`]; returns how many.
pub fn clear_pending_restore() -> usize {
    with_rt(|rt| {
        let n = rt.pending_restore.len();
        rt.pending_restore.clear();
        n
    })
}

/// Outcome of [`restore_named`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RestoreReport {
    /// Signals that received their saved value.
    pub restored: usize,
    /// Entries kept for a signal not created yet.
    pub pending: usize,
    /// Names whose saved text no longer decodes as the signal's type.
    pub mismatched: Vec<String>,
}

/// Listener registration with automatic removal (RAII). It can also hold an
/// arbitrary guard (a [`Scope`], for example); dropping the subscription
/// drops the guard.
pub struct DisposableSubscription {
    target: Option<(Key, u64)>,
    guard: Option<Box<dyn Any>>,
}

impl DisposableSubscription {
    /// A subscription that only keeps `guard` alive until it is dropped.
    pub fn from_guard(guard: impl Any) -> Self {
        Self {
            target: None,
            guard: Some(Box::new(guard)),
        }
    }
    /// Keeps `extra` alive together with this subscription.
    pub fn with_guard(mut self, extra: impl Any) -> Self {
        let previous = self.guard.take();
        self.guard = Some(Box::new((previous, extra)));
        self
    }
}

impl std::fmt::Debug for DisposableSubscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DisposableSubscription")
            .field("listener", &self.target.map(|(_, id)| id))
            .finish()
    }
}

impl Drop for DisposableSubscription {
    fn drop(&mut self) {
        let Some((key, id)) = self.target.take() else {
            return;
        };
        // The closure drops after the runtime borrow ends.
        let removed = RUNTIME
            .try_with(|rt| match rt.try_borrow_mut() {
                Ok(mut rt) => rt.node_mut(key).and_then(|n| {
                    let list = n.listeners.as_ref()?;
                    let at = list.iter().position(|(i, _)| *i == id)?;
                    let mut rest = list.to_vec();
                    let removed = rest.remove(at);
                    let rest = (!rest.is_empty()).then(|| ListenerList::from(rest));
                    Some((removed, std::mem::replace(&mut n.listeners, rest)))
                }),
                Err(_) => {
                    note_dispose_failure();
                    None
                }
            })
            .ok()
            .flatten();
        drop(removed);
    }
}

/// Derived value, recomputed lazily and only when a source really changed.
/// ```
/// use iron_engine_core::core::graph::{Computed, Signal};
///
/// let width = Signal::new(2_i32);
/// let height = Signal::new(3_i32);
/// let area = Computed::new(move || width.get() * height.get());
/// assert_eq!(area.try_get(), Some(6));
/// height.set(10);
/// assert_eq!(area.try_get(), Some(20));
/// ```
pub struct Computed<T> {
    key: Key,
    _marker: PhantomData<fn() -> T>,
}
impl<T> Clone for Computed<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Computed<T> {}
impl<T> PartialEq for Computed<T> {
    /// Same node (not same value).
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}
impl<T> Eq for Computed<T> {}
impl<T> std::fmt::Debug for Computed<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("graph::Computed")
            .field("key", &self.key)
            .finish()
    }
}

impl<T: PartialEq + 'static> Computed<T> {
    /// Creates a computed value that derives its contents from `f`. Its
    /// dependents are notified only when the new value differs (`!=`).
    #[track_caller]
    pub fn new(f: impl Fn() -> T + 'static) -> Self {
        Self::build(f, Location::caller(), |a: &T, b: &T| a == b)
    }
}

impl<T: 'static> Computed<T> {
    /// Whether the computed is still alive in its graph.
    pub fn is_alive(&self) -> bool {
        with_rt(|rt| rt.node(self.key).is_some())
    }
    /// Like [`new`](Self::new), with `same(old, new)` deciding when a
    /// recomputed value counts as unchanged (dependents are not notified).
    /// For `NaN`, or for comparing only part of the value; `T` needs no
    /// `PartialEq`.
    #[track_caller]
    pub fn new_with(f: impl Fn() -> T + 'static, same: impl Fn(&T, &T) -> bool + 'static) -> Self {
        Self::build(f, Location::caller(), same)
    }
    fn build(
        f: impl Fn() -> T + 'static,
        at: Here,
        same: impl Fn(&T, &T) -> bool + 'static,
    ) -> Self {
        let compute: Compute = Rc::new(move |old: Option<&Slot>| {
            let value = f();
            // The value goes into the previous cell. A busy cell (being
            // read right now) counts as "no previous value" and gets a new one.
            let Some(mut current) = old
                .and_then(|o| cell::<T>(o))
                .and_then(|c| c.try_borrow_mut().ok())
            else {
                return Recomputed::New(new_slot(value));
            };
            if same(&current, &value) {
                drop(current);
                drop(value);
                return Recomputed::InPlace { changed: false };
            }
            let previous = std::mem::replace(&mut *current, value);
            // The old value drops outside the cell's borrow.
            drop(current);
            drop(previous);
            Recomputed::InPlace { changed: true }
        });
        let key = with_rt(|rt| rt.insert(Kind::Computed(compute), None, State::Dirty, at));
        Self {
            key,
            _marker: PhantomData,
        }
    }
    /// Applies `f` to the current value without cloning it; `None` if reading
    /// it would form a cycle, is nested deeper than [`MAX_COMPUTE_DEPTH`], or
    /// it was dropped.
    pub fn try_with<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.read(f).ok()
    }
    /// Like [`try_with`](Self::try_with), with the reason of a
    /// failure ([`SignalError::Cycle`] or [`SignalError::Disposed`]).
    pub fn read<R>(&self, f: impl FnOnce(&T) -> R) -> Result<R, SignalError> {
        let key = self.key;
        // Reading a computed from inside its own evaluation is a cycle; a
        // nesting deeper than the limit is cut the same way.
        // A clean (cached) computed is tracked and read in this one
        // borrow; only a stale one takes the update path.
        enum Fast {
            Cycle,
            Deep,
            Cached(Option<Slot>),
            Stale { outermost: bool },
        }
        let fast = with_rt(|rt| {
            if rt.computing.contains(&key) {
                rt.stats.cycles += 1;
                return Fast::Cycle;
            }
            if rt.computing.len() >= MAX_COMPUTE_DEPTH {
                // Stop here, but stay a dependency of the reader: the
                // outermost read evaluates this node later and the change
                // reaches the reader through this edge.
                rt.stats.depth_cuts += 1;
                rt.track(key);
                if !rt.deep_cuts.contains(&key) {
                    rt.deep_cuts.push(key);
                }
                return Fast::Deep;
            }
            match rt.node(key) {
                Some(n) if n.state == State::Clean && n.value.is_some() => {
                    let slot = n.value.clone();
                    rt.track(key);
                    Fast::Cached(slot)
                }
                Some(_) => Fast::Stale {
                    outermost: rt.computing.is_empty(),
                },
                None => Fast::Cached(None),
            }
        });
        let outermost = match fast {
            Fast::Cycle => return Err(SignalError::Cycle),
            Fast::Deep => {
                if let Some(at) = created_at(key) {
                    warn_once(at, "depth", || {
                        format!(
                            "computed created at {at} is nested more than {MAX_COMPUTE_DEPTH} \
                             computeds deep: its first read takes several passes (read it once \
                             when it is created to keep the chain shallow; see \
                             stats().depth_cuts)"
                        )
                    });
                }
                return Err(SignalError::Cycle);
            }
            Fast::Cached(slot) => {
                let slot = slot.ok_or(SignalError::Disposed)?;
                return read_slot(&slot, f).ok_or(SignalError::Disposed);
            }
            Fast::Stale { outermost } => outermost,
        };
        update_if_necessary(key);
        if outermost && !with_rt(|rt| rt.deep_cuts.is_empty()) {
            settle_deep_cuts(key);
        }
        let slot = with_rt(|rt| {
            rt.track(key);
            rt.node(key).and_then(|n| n.value.clone())
        })
        .ok_or(SignalError::Disposed)?;
        read_slot(&slot, f).ok_or(SignalError::Disposed)
    }
}

/// Finishes a first evaluation that was cut at [`MAX_COMPUTE_DEPTH`].
/// Everything above a cut node is marked, then the node is evaluated from a
/// fresh stack (its own evaluation may cut deeper, and those are done next);
/// last, `top` is pulled again by the iterative update, one level at a time.
#[cold]
#[inline(never)]
fn settle_deep_cuts(top: Key) {
    let mut settled = false;
    // Marked before the cut node is evaluated: its evaluation already sets
    // its readers dirty, and a dirty node stops the walk up the chain.
    while let Some(cut) = with_rt(|rt| {
        let cut = rt.deep_cuts.pop()?;
        rt.mark_downstream(cut, State::Dirty);
        Some(cut)
    }) {
        update_if_necessary(cut);
        settled = true;
    }
    if !settled {
        return;
    }
    update_if_necessary(top);
    // Effects that read the cut values before they were settled run again.
    flush_effects();
}

impl<T: Clone + 'static> Computed<T> {
    /// Returns a clone of the current value, or `None` on a cycle or if dropped.
    pub fn try_get(&self) -> Option<T> {
        self.try_with(T::clone)
    }
}

impl<T: Clone + Default + 'static> Computed<T> {
    /// Clone of the current value; `T::default()` on a cycle or if disposed.
    pub fn get(&self) -> T {
        self.try_get().unwrap_or_default()
    }
}

/// Side effect that re-runs when anything it read changes.
///
/// An effect owns what each run creates. Signals, computeds, nested
/// effects, child owners and [`on_cleanup`] callbacks created during a run are
/// disposed right before the next run and when the effect itself is disposed.
/// Effects run shallowest first: an effect created inside another one runs
/// after it, so a parent that rebuilds its children never lets a stale child
/// run first.
#[derive(Debug, Clone, Copy)]
pub struct Effect {
    key: Key,
}

impl Effect {
    /// Runs `f` now and again after each change of what it read.
    #[track_caller]
    pub fn new(f: impl Fn() + 'static) -> Self {
        Self::new_at(Location::caller(), f)
    }
    /// [`new`](Self::new) recorded as created at `at`: a wrapper made inside
    /// a closure passes on the line of its own caller.
    pub(crate) fn new_at(at: &'static Location<'static>, f: impl Fn() + 'static) -> Self {
        let key = with_rt(|rt| {
            // A child of the current owner (made now if that is a running
            // effect's: this effect belongs to it).
            let parent = rt.current_owner();
            let depth = parent.as_ref().map_or(0, |p| p.borrow().depth + 1);
            rt.insert(
                Kind::Effect(Box::new(EffectData {
                    run: Rc::new(f),
                    owner: None,
                    parent: parent.as_ref().map(Rc::downgrade),
                    depth,
                })),
                None,
                State::Dirty,
                at,
            )
        });
        update_if_necessary(key);
        Self { key }
    }
    /// Whether the effect is still alive in its graph.
    pub fn is_alive(&self) -> bool {
        with_rt(|rt| rt.node(self.key).is_some())
    }
    /// Disposes the effect now: what its last run created is disposed too.
    pub fn dispose(self) {
        dispose_key(self.key);
    }
    /// How many reactive values (signals, computeds) the last run
    /// read; `0` for an effect that reads none and so never runs again.
    pub fn source_count(&self) -> usize {
        with_rt(|rt| rt.node(self.key).map_or(0, |n| n.sources.len()))
    }
}

/// Effects waiting to run, in buckets by owner depth: shallower first, and in
/// arrival order inside a bucket. Push and pop are O(1).
#[derive(Default)]
struct EffectQueue {
    buckets: Vec<std::collections::VecDeque<Key>>,
    len: usize,
    min: usize,
}

impl EffectQueue {
    fn push(&mut self, depth: u32, key: Key) {
        let depth = depth as usize;
        if self.buckets.len() <= depth {
            self.buckets
                .resize_with(depth + 1, std::collections::VecDeque::new);
        }
        if let Some(bucket) = self.buckets.get_mut(depth) {
            bucket.push_back(key);
        }
        self.min = if self.len == 0 {
            depth
        } else {
            self.min.min(depth)
        };
        self.len += 1;
    }
    fn pop(&mut self) -> Option<Key> {
        while self.len > 0 {
            match self.buckets.get_mut(self.min) {
                Some(bucket) => {
                    if let Some(key) = bucket.pop_front() {
                        self.len -= 1;
                        return Some(key);
                    }
                    self.min += 1;
                }
                None => {
                    // Unreachable while `len` is right; reset defensively.
                    self.len = 0;
                }
            }
        }
        None
    }
    fn remove(&mut self, key: Key) {
        if self.len == 0 {
            return;
        }
        for bucket in &mut self.buckets {
            let before = bucket.len();
            bucket.retain(|k| *k != key);
            self.len -= before - bucket.len();
        }
    }
    fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Shared state of one [`Owner`]: the nodes, child owners, cleanups and
/// context values it owns.
#[derive(Default)]
struct OwnerData {
    nodes: Vec<Key>,
    children: Vec<OwnerRef>,
    cleanups: Vec<Box<dyn FnOnce()>>,
    contexts: Vec<(std::any::TypeId, Rc<dyn Any>)>,
    parent: Option<std::rc::Weak<RefCell<OwnerData>>>,
    depth: u32,
    /// Where the owner was created ([`Scope::new`], [`Scope::child`]); `None`
    /// for the owner of an effect's runs.
    #[cfg(feature = "inspector")]
    created: Option<Here>,
}

type OwnerRef = Rc<RefCell<OwnerData>>;

impl OwnerData {
    /// A child of `parent` (a root when `None`). Not registered in the
    /// parent's children: callers that need the cascade do that.
    fn child_of(parent: Option<&OwnerRef>) -> OwnerRef {
        let depth = parent.map_or(0, |p| p.borrow().depth + 1);
        let mut data = OwnerData::default();
        data.parent = parent.map(Rc::downgrade);
        data.depth = depth;
        Rc::new(RefCell::new(data))
    }
    fn is_empty(&self) -> bool {
        self.nodes.is_empty()
            && self.children.is_empty()
            && self.cleanups.is_empty()
            && self.contexts.is_empty()
    }
    /// Moves out everything this owner holds, for disposal.
    fn take(&mut self) -> OwnerParts {
        OwnerParts {
            nodes: std::mem::take(&mut self.nodes),
            children: std::mem::take(&mut self.children),
            cleanups: std::mem::take(&mut self.cleanups),
            contexts: std::mem::take(&mut self.contexts),
        }
    }
}

impl Drop for OwnerData {
    /// The last handle of an effect's owner goes with the effect node: what
    /// the last run created is disposed here (outside any runtime borrow, as
    /// removed nodes are always dropped after the borrow ends).
    fn drop(&mut self) {
        if !self.is_empty() {
            self.take().dispose();
        }
    }
}

struct OwnerParts {
    nodes: Vec<Key>,
    children: Vec<OwnerRef>,
    cleanups: Vec<Box<dyn FnOnce()>>,
    contexts: Vec<(std::any::TypeId, Rc<dyn Any>)>,
}

/// Frees nodes when dropped, so they are freed even if a cleanup panics.
struct FreeNodes(Vec<Key>);

impl Drop for FreeNodes {
    fn drop(&mut self) {
        let keys = std::mem::take(&mut self.0);
        if keys.is_empty() {
            return;
        }
        let removed: Vec<Node> = RUNTIME
            .try_with(|rt| match rt.try_borrow_mut() {
                Ok(mut rt) => keys
                    .into_iter()
                    .rev()
                    .filter_map(|key| rt.remove(key))
                    .collect(),
                Err(_) => {
                    note_dispose_failure();
                    Vec::new()
                }
            })
            .unwrap_or_default();
        // User values and closures drop here, after the runtime borrow ended,
        // so their own destructors may touch the graph.
        drop(removed);
    }
}

impl OwnerParts {
    /// Child owners first, then cleanups (newest first, untracked), then the
    /// nodes (newest first). The nodes are freed even if a cleanup panics.
    fn dispose(self) {
        let OwnerParts {
            nodes,
            children,
            cleanups,
            contexts,
        } = self;
        let _free = FreeNodes(nodes);
        let _contexts = contexts;
        for child in children.iter().rev() {
            dispose_owner(child);
        }
        drop(children);
        if !cleanups.is_empty() {
            run_untracked(|| {
                for cleanup in cleanups.into_iter().rev() {
                    cleanup();
                }
            });
        }
    }
}

/// Disposes what `owner` holds now. The owner stays usable (empty).
fn dispose_owner(owner: &OwnerRef) {
    let parts = owner.borrow_mut().take();
    parts.dispose();
}

/// [`untrack`] that also works while the thread's runtime is being torn down.
fn run_untracked(f: impl FnOnce()) {
    let previous = RUNTIME
        .try_with(|rt| rt.try_borrow_mut().ok().and_then(|mut r| r.observer.take()))
        .ok()
        .flatten();
    let _restore = Restore(|| {
        if previous.is_some() {
            let _ = RUNTIME.try_with(|rt| {
                if let Ok(mut rt) = rt.try_borrow_mut() {
                    rt.observer = previous;
                }
            });
        }
    });
    f();
}

/// Registers `f` to run when the current owner is disposed. Inside an
/// [`Effect`] that is right before its next run and when the effect is
/// disposed, so a run can undo what it set up (a timer, a subscription, a
/// native resource). Cleanups run newest first, untracked.
///
/// With no current owner the callback can never run: it is dropped without
/// running and counted in [`stats`]`().orphan_cleanups`.
/// ```
/// use iron_engine_core::core::graph::{on_cleanup, Effect, Signal};
/// use std::{cell::Cell, rc::Rc};
///
/// let page = Signal::new(1_u32);
/// let closed = Rc::new(Cell::new(0));
/// let seen = closed.clone();
/// let effect = Effect::new(move || {
///     let _open = page.get();
///     let seen = seen.clone();
///     on_cleanup(move || seen.set(seen.get() + 1));
/// });
/// page.set(2); // the first run is cleaned up before the second
/// assert_eq!(closed.get(), 1);
/// effect.dispose();
/// assert_eq!(closed.get(), 2);
/// ```
pub fn on_cleanup(f: impl FnOnce() + 'static) {
    let f: Box<dyn FnOnce()> = Box::new(f);
    let orphan = with_rt(|rt| match rt.current_owner() {
        Some(owner) => {
            owner.borrow_mut().cleanups.push(f);
            None
        }
        None => {
            rt.stats.orphan_cleanups += 1;
            Some(f)
        }
    });
    drop(orphan);
}

/// The owner of a widget's reactive state is a [`Scope`]; the alias names that
/// role (`Owner::new()` per widget, disposed on unmount/drop).
pub type Owner = Scope;

/// Owns the nodes created while it is current. Dropping it disposes them,
/// so a widget's signals, computeds and effects die with the widget.
///
/// Owners form a tree. [`child`](Self::child) creates an owner that is
/// disposed together with its parent; [`Scope::new`] is always a root (widgets
/// create their own owners while another is current, and those stay
/// independent). Dropping an owner disposes, in order, its children, its
/// [`on_cleanup`] callbacks (newest first) and its nodes (newest first).
pub struct Scope {
    data: OwnerRef,
}

impl Default for Scope {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn default() -> Self {
        let data: OwnerRef = Rc::default();
        #[cfg(feature = "inspector")]
        inspect::note_root_owner(&data, Location::caller());
        Scope { data }
    }
}

impl std::fmt::Debug for Scope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let data = self.data.borrow();
        f.debug_struct("Scope")
            .field("nodes", &data.nodes.len())
            .field("children", &data.children.len())
            .field("depth", &data.depth)
            .finish()
    }
}

impl Scope {
    /// Creates an empty root owner.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new() -> Self {
        Self::default()
    }
    /// An owner disposed together with this one (before this one's own
    /// nodes). Dropping the child first is fine: it is then detached from the
    /// parent.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn child(&self) -> Scope {
        let data = OwnerData::child_of(Some(&self.data));
        #[cfg(feature = "inspector")]
        {
            data.borrow_mut().created = Some(Location::caller());
        }
        self.data.borrow_mut().children.push(data.clone());
        Scope { data }
    }
    /// Runs `f` with this scope current; nodes created inside belong to it.
    pub fn run<R>(&self, f: impl FnOnce() -> R) -> R {
        let data = self.data.clone();
        with_rt(|rt| rt.scopes.push(ScopeEntry::Owner(data)));
        // The scope is popped even if `f` panics.
        let _pop = Restore(|| {
            let _ = RUNTIME.try_with(|rt| {
                if let Ok(mut rt) = rt.try_borrow_mut() {
                    rt.scopes.pop();
                }
            });
        });
        f()
    }
    /// Number of nodes owned by the scope (not counting child owners).
    pub fn len(&self) -> usize {
        self.data.borrow().nodes.len()
    }
    /// Whether the scope owns no nodes.
    pub fn is_empty(&self) -> bool {
        self.data.borrow().nodes.is_empty()
    }
    /// Disposes everything the owner holds now and keeps it usable, as if it
    /// had been dropped and created again (attached child owners are emptied).
    pub fn clear(&self) {
        dispose_owner(&self.data);
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        dispose_owner(&self.data);
        let parent = self
            .data
            .borrow()
            .parent
            .as_ref()
            .and_then(std::rc::Weak::upgrade);
        if let Some(parent) = parent {
            if let Ok(mut parent) = parent.try_borrow_mut() {
                parent.children.retain(|c| !Rc::ptr_eq(c, &self.data));
            }
        }
    }
}

/// Frees one node now (see [`Signal::dispose`]); no-op if already gone or if
/// the runtime is busy being torn down.
fn dispose_key(key: Key) {
    let removed = RUNTIME
        .try_with(|rt| match rt.try_borrow_mut() {
            Ok(mut rt) => rt.remove(key),
            Err(_) => {
                note_dispose_failure();
                None
            }
        })
        .unwrap_or_default();
    drop(removed);
}

/// Live nodes on this thread, for leak tests and diagnostics.
pub fn live_node_count() -> usize {
    with_rt(|rt| rt.nodes.iter().filter(|n| n.is_some()).count())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn computed_tracks_dependencies_automatically_and_is_lazy() {
        let runs = Rc::new(Cell::new(0));
        let a = Signal::new(2);
        let counter = runs.clone();
        let double = Computed::new(move || {
            counter.set(counter.get() + 1);
            a.get() * 2
        });
        assert_eq!(runs.get(), 0, "computed must be lazy");
        assert_eq!(double.try_get(), Some(4));
        assert_eq!(double.try_get(), Some(4));
        assert_eq!(runs.get(), 1, "unchanged sources must not recompute");
        a.set_if_changed(5);
        assert_eq!(runs.get(), 1, "still lazy after a write");
        assert_eq!(double.try_get(), Some(10));
        assert_eq!(runs.get(), 2);
        a.set_if_changed(5);
        assert_eq!(double.try_get(), Some(10));
        assert_eq!(runs.get(), 2, "equal write is silent");
    }

    #[test]
    fn diamond_is_glitch_free_and_runs_each_node_once() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let a = Signal::new(1);
        let b = Computed::new(move || a.get() + 1);
        let c = Computed::new(move || a.get() * 10);
        let log = seen.clone();
        let runs = Rc::new(Cell::new(0));
        let r = runs.clone();
        let _effect = Effect::new(move || {
            r.set(r.get() + 1);
            log.borrow_mut().push((b.get(), c.get()));
        });
        a.set(2);
        assert_eq!(
            *seen.borrow(),
            vec![(2, 10), (3, 20)],
            "no mixed old/new pair"
        );
        assert_eq!(runs.get(), 2);
    }

    #[test]
    fn unchanged_computed_stops_propagation() {
        let a = Signal::new(3);
        let parity = Computed::new(move || a.get() % 2);
        let runs = Rc::new(Cell::new(0));
        let r = runs.clone();
        let _e = Effect::new(move || {
            let _ = parity.get();
            r.set(r.get() + 1);
        });
        a.set(5); // parity stays 1
        assert_eq!(
            runs.get(),
            1,
            "effect must not rerun when the derived value is equal"
        );
        a.set(6);
        assert_eq!(runs.get(), 2);
    }

    #[test]
    fn batch_runs_effects_once_and_dynamic_dependencies_update() {
        let flag = Signal::new(true);
        let x = Signal::new(1);
        let y = Signal::new(100);
        let out = Rc::new(Cell::new(0));
        let runs = Rc::new(Cell::new(0));
        let (o, r) = (out.clone(), runs.clone());
        let _e = Effect::new(move || {
            r.set(r.get() + 1);
            let v = if flag.get() { x.get() } else { y.get() };
            o.set(v);
        });
        batch(|| {
            x.set(2);
            x.set(3);
        });
        assert_eq!((out.get(), runs.get()), (3, 2));
        flag.set(false);
        assert_eq!((out.get(), runs.get()), (100, 3));
        x.set(50); // no longer a dependency
        assert_eq!(runs.get(), 3);
        y.set(7);
        assert_eq!((out.get(), runs.get()), (7, 4));
    }

    #[test]
    fn reruns_keep_exactly_one_edge_per_dependency() {
        let edges = |k: Key| {
            with_rt(|rt| {
                rt.node(k).map(|n| {
                    let unread = n.sources.len() - n.cursor as usize;
                    (n.observers.len(), n.sources.len(), unread)
                })
            })
        };
        let flag = Signal::new(true);
        let x = Signal::new(1);
        let c = Computed::new(move || if flag.get() { x.get() } else { 0 } + x.get());
        let e = Effect::new(move || {
            std::hint::black_box(c.get() + x.get());
        });
        for v in 0..20 {
            x.set(v);
        }
        assert_eq!(edges(x.key), Some((2, 0, 0)), "c and e, once each");
        assert_eq!(edges(c.key), Some((1, 2, 0)));
        flag.set(false);
        assert_eq!(edges(flag.key), Some((1, 0, 0)));
        assert_eq!(edges(x.key), Some((2, 0, 0)), "x still read once by c");
        assert_eq!(edges(e.key), Some((0, 2, 0)));
    }

    /// A recompute writes into the computed's cell (no new cell per
    /// recompute); an equal value keeps the old one and notifies nobody; a
    /// cell being read right now gets a new cell, and the read in progress
    /// keeps seeing the value it started with.
    #[test]
    fn recompute_writes_in_place_and_a_busy_cell_gets_a_new_one() {
        let s = Signal::new(1_i32);
        let c = Computed::new(move || s.get() / 2);
        let runs = Rc::new(Cell::new(0));
        let r = runs.clone();
        let _e = Effect::new(move || {
            std::hint::black_box(c.get());
            r.set(r.get() + 1);
        });
        let slot = || with_rt(|rt| rt.node(c.key).and_then(|n| n.value.clone()));
        let first = slot();
        assert!(first.is_some());
        let same_cell = || {
            first
                .as_ref()
                .is_some_and(|f| slot().is_some_and(|now| Rc::ptr_eq(f, &now)))
        };
        s.set(4);
        assert_eq!(c.get(), 2);
        assert!(same_cell(), "same cell");
        assert_eq!(runs.get(), 2);
        s.set(5); // 5 / 2 == 4 / 2: unchanged
        assert_eq!(runs.get(), 2, "an equal value notifies nobody");
        assert!(same_cell());
        drop(first);
        let seen = c.try_with(|outer| {
            s.set(20); // the effect re-reads c while `outer` is borrowed
            (*outer, c.get())
        });
        assert_eq!(seen, Some((2, 10)), "the read in progress keeps its value");
        assert_eq!(c.get(), 10);
        assert_eq!(runs.get(), 3);
    }

    /// Sources are compared with the previous run position by position;
    /// a run that reads them in another order, twice, fewer or more keeps
    /// exactly one edge per source it read and unlinks the rest.
    #[test]
    fn positional_reuse_handles_reorders_repeats_and_dropped_reads() {
        let order = Rc::new(RefCell::new(vec![0_usize, 1, 2]));
        let signals = [
            Signal::new(0),
            Signal::new(0),
            Signal::new(0),
            Signal::new(0),
        ];
        let tick = Signal::new(0);
        let runs = Rc::new(Cell::new(0));
        let (o, r) = (order.clone(), runs.clone());
        let e = Effect::new(move || {
            r.set(r.get() + 1);
            std::hint::black_box(tick.get());
            for &i in o.borrow().iter() {
                if let Some(s) = signals.get(i) {
                    std::hint::black_box(s.get());
                }
            }
        });
        let linked = |i: usize| {
            with_rt(|rt| {
                let source = signals.get(i).map(|s| s.key);
                let observed = source
                    .and_then(|k| rt.node(k))
                    .is_some_and(|n| n.observers.contains(&e.key));
                let listed = rt
                    .node(e.key)
                    .is_some_and(|n| n.sources.iter().filter(|k| Some(**k) == source).count() == 1);
                observed && listed
            })
        };
        let sources = || with_rt(|rt| rt.node(e.key).map(|n| (n.sources.clone(), n.cursor)));
        let keys = |is: &[usize]| -> Vec<Key> {
            std::iter::once(tick.key)
                .chain(is.iter().filter_map(|i| signals.get(*i).map(|s| s.key)))
                .collect()
        };
        let cases: [&[usize]; 5] = [&[2, 0], &[2, 0, 2, 0], &[3, 1, 2, 0], &[1], &[0, 1, 2, 3]];
        for case in cases {
            *order.borrow_mut() = case.to_vec();
            let before = runs.get();
            tick.set(before);
            assert_eq!(runs.get(), before + 1, "{case:?}");
            let mut read: Vec<usize> = Vec::new();
            for i in case {
                if !read.contains(i) {
                    read.push(*i);
                }
            }
            let (list, cursor) = sources().unwrap_or_default();
            assert_eq!(list, keys(&read), "{case:?}: read order, once each");
            assert_eq!(cursor as usize, read.len() + 1);
            for i in 0..4 {
                assert_eq!(linked(i), read.contains(&i), "{case:?}, source {i}");
                let before = runs.get();
                if let Some(s) = signals.get(i) {
                    s.set(2);
                }
                let expected = before + u32::from(read.contains(&i));
                assert_eq!(runs.get(), expected, "{case:?}: write to {i}");
            }
        }
    }

    #[test]
    fn scope_disposes_its_nodes_and_handles_become_dead() {
        let before = live_node_count();
        let scope = Scope::new();
        let (s, c) = scope.run(|| {
            let s = Signal::new(1);
            let c = Computed::new(move || s.get() + 1);
            let _e = Effect::new(move || {
                let _ = c.get();
            });
            (s, c)
        });
        assert_eq!(scope.len(), 3);
        assert_eq!(c.try_get(), Some(2));
        drop(scope);
        assert_eq!(live_node_count(), before);
        assert!(!s.is_alive());
        assert_eq!(s.try_get(), None);
        assert_eq!(c.try_get(), None);
        s.set(9); // writing a dead handle is a no-op
                  // A recycled slot does not resurrect the old handle.
        let fresh = Signal::new(42);
        assert_eq!(fresh.try_get(), Some(42));
        assert_eq!(s.try_get(), None);
    }

    #[test]
    fn effect_may_write_signals_without_deadlock() {
        let a = Signal::new(1);
        let b = Signal::new(0);
        let _e = Effect::new(move || {
            let v = a.get();
            b.set(v * 2);
        });
        assert_eq!(b.try_get(), Some(2));
        a.set(4);
        assert_eq!(b.try_get(), Some(8));
    }

    #[test]
    fn computed_reading_itself_is_cut_as_a_cycle() {
        let slot: Rc<Cell<Option<Computed<i32>>>> = Rc::new(Cell::new(None));
        let inner = slot.clone();
        let before = stats();
        let a = Computed::new(move || {
            // Reads itself: must neither recurse nor hang.
            let own = inner.get().and_then(|c| c.try_get()).unwrap_or(-1);
            own + 1
        });
        slot.set(Some(a));
        assert_eq!(a.try_get(), Some(0));
        assert!(stats().since(before).cycles >= 1);
    }

    #[test]
    fn mutually_dependent_computeds_terminate() {
        let slot_a: Rc<Cell<Option<Computed<i32>>>> = Rc::new(Cell::new(None));
        let slot_b: Rc<Cell<Option<Computed<i32>>>> = Rc::new(Cell::new(None));
        let (sa, sb) = (slot_a.clone(), slot_b.clone());
        let a = Computed::new(move || sb.get().and_then(|b| b.try_get()).unwrap_or(1) + 1);
        let b = Computed::new(move || sa.get().and_then(|a| a.try_get()).unwrap_or(1) + 1);
        slot_a.set(Some(a));
        slot_b.set(Some(b));
        let before = stats();
        let _ = a.get();
        assert!(stats().since(before).cycles >= 1, "cycle must be counted");
    }

    #[test]
    fn effect_that_retriggers_itself_is_cut() {
        let counter = Signal::new(0_u64);
        let before = stats();
        let _e = Effect::new(move || {
            let v = counter.get();
            counter.set(v + 1); // always different: would loop forever
        });
        let delta = stats().since(before);
        assert!(delta.cycles >= 1);
        assert!(delta.effect_runs <= u64::from(MAX_EFFECT_RERUNS) + 2);
    }

    #[test]
    fn batch_coalesces_effects_across_nested_batches() {
        let a = Signal::new(0);
        let b = Signal::new(0);
        let runs = Rc::new(Cell::new(0));
        let r = runs.clone();
        let _e = Effect::new(move || {
            let _ = (a.get(), b.get());
            r.set(r.get() + 1);
        });
        batch(|| {
            a.set(1);
            batch(|| b.set(1));
            assert_eq!(runs.get(), 1, "inner batch must not flush");
            a.set(2);
        });
        assert_eq!(runs.get(), 2, "one run for the whole outer batch");
    }

    #[test]
    fn equal_set_runs_nothing() {
        let a = Signal::new(String::from("x"));
        let before = stats();
        let _e = Effect::new(move || {
            let _ = a.get();
        });
        let after_create = stats();
        a.set_if_changed("x".into());
        assert_eq!(stats().since(after_create).effect_runs, 0);
        assert_eq!(after_create.since(before).effect_runs, 1);
    }

    #[test]
    fn dropping_a_node_may_touch_the_graph_from_its_destructor() {
        struct Poke(Signal<i32>);
        impl Drop for Poke {
            fn drop(&mut self) {
                self.0.set(99);
            }
        }
        let target = Signal::new(0);
        let scope = Scope::new();
        scope.run(|| {
            let poke = Poke(target);
            let s = Signal::new(1);
            let _ = Computed::new(move || {
                let _keep = &poke;
                s.get()
            });
        });
        drop(scope);
        assert_eq!(target.try_get(), Some(99));
    }

    /// Owns a scope: dropping this value disposes nodes of the scope.
    struct OwnsScope {
        _scope: Scope,
    }

    #[test]
    fn replaced_value_owning_a_scope_is_dropped_outside_the_runtime_borrow() {
        let baseline = live_node_count();
        let failures = stats().dispose_failures;
        let inner = Scope::new();
        inner.run(|| {
            let _ = Signal::new(1);
            let _ = Signal::new(2);
        });
        assert_eq!(live_node_count(), baseline + 2);
        let holder = Signal::new_unscoped(OwnsScope { _scope: inner });
        let before = live_node_count();
        holder.set(OwnsScope {
            _scope: Scope::new(),
        });
        assert_eq!(live_node_count(), before - 2, "old scope must be disposed");
        holder.update(|v| {
            *v = OwnsScope {
                _scope: Scope::new(),
            }
        });
        holder.dispose();
        assert_eq!(live_node_count(), baseline);
        assert_eq!(stats().dispose_failures, failures);
    }

    #[test]
    fn reentrant_reads_of_the_same_signal_work() {
        let a = Signal::new(7);
        let inner = a.try_with(|x| (*x, a.try_with(|y| *y + 1)));
        assert_eq!(inner, Some((7, Some(8))));
        let c = Computed::new(move || a.get() * 2);
        assert_eq!(c.try_with(|x| c.try_with(|y| *x + *y)), Some(Some(28)));
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
    )]
    #[allow(clippy::panic)]
    fn panicking_closures_do_not_lose_values_or_leave_state_stuck() {
        use std::panic::{catch_unwind, AssertUnwindSafe};
        let a = Signal::new(5);
        assert!(catch_unwind(AssertUnwindSafe(|| a.with(|_| -> i32 { panic!("boom") }))).is_err());
        assert_eq!(a.try_get(), Some(5));
        assert!(catch_unwind(AssertUnwindSafe(|| a.update(|_| panic!("boom")))).is_err());
        assert_eq!(a.try_get(), Some(5));
        // batch depth restored: an effect still runs after a write.
        let runs = Rc::new(Cell::new(0));
        let r = runs.clone();
        let _e = Effect::new(move || {
            let _ = a.get();
            r.set(r.get() + 1);
        });
        assert!(catch_unwind(AssertUnwindSafe(|| batch(|| panic!("boom")))).is_err());
        a.set(6);
        assert_eq!(runs.get(), 2, "batch_depth must be restored after a panic");
        // scope stack restored: a node created afterwards is not in the scope.
        let scope = Scope::new();
        assert!(catch_unwind(AssertUnwindSafe(|| scope.run(|| panic!("boom")))).is_err());
        let _outside = Signal::new(1);
        assert_eq!(scope.len(), 0);
        // panicking effect: flushing flag and observer restored.
        let trigger = Signal::new(0);
        let _bad = Effect::new(move || {
            if trigger.get() == 1 {
                panic!("boom");
            }
        });
        assert!(catch_unwind(AssertUnwindSafe(|| trigger.set(1))).is_err());
        assert!(!is_tracking());
        a.set(7);
        assert_eq!(
            runs.get(),
            3,
            "flushing flag must be restored after a panic"
        );
        // panicking computed: observer/computing restored.
        let trig2 = Signal::new(0);
        let bad = Computed::new(move || {
            if trig2.get() == 1 {
                panic!("boom");
            }
            0
        });
        assert_eq!(bad.try_get(), Some(0));
        trig2.set(1);
        assert!(catch_unwind(AssertUnwindSafe(|| bad.get())).is_err());
        assert!(!is_tracking());
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "wasm32 aborts on panic, catch_unwind cannot catch"
    )]
    fn dispose_while_runtime_is_busy_is_counted() {
        use std::panic::{catch_unwind, AssertUnwindSafe};
        let a = Signal::new(1);
        let before = stats().dispose_failures;
        let _ = catch_unwind(AssertUnwindSafe(|| with_rt(|_| a.dispose())));
        assert_eq!(stats().dispose_failures, before + 1);
        // cleanup: the node leaked; free it now.
        a.dispose();
    }

    #[test]
    fn use_after_dispose_is_defined_and_counted() {
        let owner = Owner::new();
        let s = Signal::new_in(&owner, String::from("x"));
        let seen = Rc::new(Cell::new(0));
        let n = seen.clone();
        let sub = s.subscribe_disposable(move || n.set(n.get() + 1));
        drop(owner);
        let before = stats().dead_accesses;
        assert_eq!(s.get(), "", "default after dispose");
        assert_eq!(s.try_get(), None);
        s.set("y".into());
        s.update(|v| v.push('z'));
        assert!(!s.set_if_changed("w".into()));
        let late = s.subscribe_disposable(|| {});
        assert_eq!(s.listener_count(), 0);
        drop((sub, late));
        assert_eq!(seen.get(), 0);
        assert!(stats().dead_accesses >= before + 5);
    }

    #[test]
    fn listeners_are_synchronous_and_freed_with_the_node() {
        let owner = Owner::new();
        let s = Signal::new_in(&owner, 0_u8);
        let seen = Rc::new(Cell::new(0));
        let n = seen.clone();
        s.subscribe(move || n.set(n.get() + 1));
        s.set(0); // `set` always notifies
        assert!(!s.set_if_changed(0));
        assert_eq!(seen.get(), 1);
        assert_eq!(Rc::strong_count(&seen), 2);
        drop(owner);
        assert_eq!(Rc::strong_count(&seen), 1, "listener freed with the node");
    }

    #[test]
    fn named_signals_snapshot_and_restore_across_a_rebuild() {
        let build = |owner: &Owner| {
            owner.run(|| {
                (
                    Signal::named("t.count", 0_i32),
                    Signal::named("t.text", String::new()),
                    Signal::named("t.list", Vec::<Option<u8>>::new()),
                )
            })
        };
        let first = Owner::new();
        let (count, text, list) = build(&first);
        assert_eq!(count.name().as_deref(), Some("t.count"));
        count.set(5);
        text.set("olá:\n".into());
        list.set(vec![Some(1), None]);
        let snap = snapshot_named();
        assert_eq!(snap.len(), 3);
        let text_form = snap.to_text();
        drop(first);
        assert!(
            snapshot_named().get("t.count").is_none(),
            "names leave with the node"
        );

        // Same process, UI rebuilt first, then restored: one effect run.
        let second = Owner::new();
        let (count, text, list) = build(&second);
        let runs = Rc::new(Cell::new(0));
        let r = runs.clone();
        second.run(|| {
            Effect::new(move || {
                let _ = (count.get(), text.get(), list.get());
                r.set(r.get() + 1);
            })
        });
        let parsed = StateSnapshot::from_text(&text_form).unwrap_or_default();
        let report = restore_named(&parsed);
        assert_eq!((report.restored, report.pending), (3, 0));
        assert_eq!(runs.get(), 2, "restore is one batch");
        assert_eq!((count.get(), text.get()), (5, String::from("olá:\n")));
        assert_eq!(list.get(), vec![Some(1), None]);
        drop(second);

        // Restored before the UI exists: values wait for `named`.
        let mut changed = parsed.clone();
        changed.insert("t.count".into(), "not a number".into());
        let report = restore_named(&changed);
        assert_eq!(report.pending, 3);
        let third = Owner::new();
        let (count, text, _) = build(&third);
        assert_eq!(
            count.get(),
            0,
            "undecodable value falls back to the initial one"
        );
        assert_eq!(text.get(), "olá:\n");
        assert_eq!(clear_pending_restore(), 0);
        // A type change on a live signal is reported, not applied.
        let report = restore_named(&changed);
        assert_eq!(report.mismatched, vec![String::from("t.count")]);
    }

    /// Propagation (`mark_downstream`) and the pull (`update_if_necessary`)
    /// used to recurse once per link: a long chain overflowed the stack.
    /// They now walk an explicit stack; a 100 000-long chain runs on a
    /// 256 KiB thread. The chain is first read link by link (each closure
    /// only reads an up-to-date source), so only the engine's own walks are deep.
    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn long_chain_does_not_overflow_the_stack() {
        let worker = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                const LEN: u64 = 100_000;
                let owner = Owner::new();
                owner.run(|| {
                    let s = Signal::new(0_u64);
                    let mut last = Computed::new(move || s.get());
                    let _ = last.get();
                    for _ in 0..LEN {
                        let prev = last;
                        last = Computed::new(move || prev.get() + 1);
                        let _ = last.get();
                    }
                    let seen = Rc::new(Cell::new(0_u64));
                    let sink = seen.clone();
                    Effect::new(move || sink.set(last.get()));
                    assert_eq!(seen.get(), LEN);
                    let before = stats();
                    s.set(5);
                    assert_eq!(seen.get(), LEN + 5);
                    assert_eq!(stats().since(before).computed_runs, LEN + 1);
                    // Same value again: only the head re-runs, the pull stops there.
                    let before = stats();
                    s.set(5);
                    assert_eq!(stats().since(before).computed_runs, 1);
                });
            });
        assert!(
            worker.is_ok_and(|w| w.join().is_ok()),
            "long chain worker failed to spawn or panicked"
        );
    }
}
