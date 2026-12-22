//! What the reactive graph of this thread holds and why it runs.
//!
//! Part of the `inspector` feature. A build without it carries none of this:
//! no place kept per owner, no list of root owners, no test on each write.
//!
//! Two readings, both for diagnostics:
//!
//! - [`inspect`] lists the live nodes (signals, computeds, effects) with their
//!   links and the owners that will free them. Each owner keeps where it was
//!   created and each root owner is listed while it lives.
//! - [`set_causality`] records, while on, which write led to which run:
//!   every observed write, every computed and effect that ran, the sources
//!   that made it run and the signals at the root of the chain.
//!   [`causality_report`] reads the recording. Off (the default), a write and
//!   a run each pay one test of an empty option.
//!
//! What the recording calls wasted work:
//!
//! - a computed that ran and produced a value equal to the one it had (its
//!   observers did not run, but its own closure did);
//! - a signal written again before anything read the previous write;
//! - an effect that ran more than once in the same flush.

use super::*;
use std::collections::{HashMap, VecDeque};

/// Events kept by a recording; older ones are dropped and counted.
const EVENT_CAPACITY: usize = 1024;
/// Nodes and links a recording follows; further ones are counted only in the
/// totals.
const TRACE_CAPACITY: usize = 8192;
/// Root signals kept per run.
const ROOT_CAPACITY: usize = 4;

/// Records where a new root owner was created and lists it for [`inspect`]
/// while it lives. The listing is skipped while the runtime is busy or being
/// torn down: the owner works the same, unlisted.
pub(super) fn note_root_owner(data: &OwnerRef, at: Here) {
    data.borrow_mut().created = Some(at);
    let _ = RUNTIME.try_with(|rt| {
        if let Ok(mut rt) = rt.try_borrow_mut() {
            rt.note_root(data);
        }
    });
}

/// What a node of the graph is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeKind {
    /// Holds a value ([`Signal`]).
    Signal,
    /// Derives a value ([`Computed`]).
    Computed,
    /// Runs a side effect ([`Effect`]).
    Effect,
}

impl NodeKind {
    /// Lowercase name (`"signal"`, `"computed"`, `"effect"`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Signal => "signal",
            Self::Computed => "computed",
            Self::Effect => "effect",
        }
    }
    fn of(kind: &Kind) -> Self {
        match kind {
            Kind::Signal => Self::Signal,
            Kind::Computed(_) => Self::Computed,
            Kind::Effect(_) => Self::Effect,
        }
    }
}

/// One live node, as [`inspect`] found it.
#[derive(Debug, Clone)]
pub struct NodeInfo {
    /// The node's identity (what [`Signal::id`] gives).
    pub id: u64,
    /// Signal, computed or effect.
    pub kind: NodeKind,
    /// `"clean"`, `"check"` (a source may have changed) or `"dirty"`.
    pub state: &'static str,
    /// Name of a [`Signal::named`] signal.
    pub name: Option<String>,
    /// Where the node was created.
    pub created: &'static Location<'static>,
    /// Nodes this one read in its last run.
    pub sources: Vec<u64>,
    /// Computeds and effects that read this node.
    pub observers: Vec<u64>,
    /// Synchronous listeners ([`Signal::subscribe`]).
    pub listeners: usize,
    /// The owner that frees the node ([`OwnerInfo::id`]); `None` for a node
    /// created with no owner current, which lives until the thread ends.
    pub owner: Option<u64>,
    /// Bytes the graph holds for the node: its slot, its value (shallow:
    /// what a `String` or `Vec` value points to is not counted), its links,
    /// listeners and name.
    pub bytes: usize,
}

/// One live owner, as [`inspect`] found it.
#[derive(Debug, Clone)]
pub struct OwnerInfo {
    /// Identity of the owner while it lives.
    pub id: u64,
    /// The owner it is disposed with.
    pub parent: Option<u64>,
    /// The effect whose runs this owner holds (what a run creates is freed
    /// before the next run).
    pub effect: Option<u64>,
    /// Where it was created (`None` for an effect's owner).
    pub created: Option<&'static Location<'static>>,
    /// Depth in the owner tree (0 for a root).
    pub depth: u32,
    /// Nodes it frees.
    pub nodes: Vec<u64>,
    /// Child owners attached to it.
    pub children: usize,
    /// [`on_cleanup`] callbacks waiting.
    pub cleanups: usize,
    /// Context values it provides.
    pub contexts: usize,
}

/// The graph of this thread at one moment ([`inspect`]).
#[derive(Debug, Clone, Default)]
pub struct GraphInspection {
    /// Every live node, in arena order.
    pub nodes: Vec<NodeInfo>,
    /// Every live owner reachable from a root or an effect.
    pub owners: Vec<OwnerInfo>,
    /// Effects waiting for the open batch or flush to end.
    pub pending_effects: usize,
}

/// What the graph holds for `node` (see [`NodeInfo::bytes`]).
fn node_bytes(node: &super::Node) -> usize {
    use std::mem::{size_of, size_of_val};
    // An `Rc` allocation carries two counters before the value.
    let rc = 2 * size_of::<usize>();
    let value = node.value.as_ref().map_or(0, |v| rc + size_of_val(&**v));
    let links = (node.sources.capacity() + node.observers.capacity()) * size_of::<Key>();
    let listeners = node
        .listeners
        .as_ref()
        .map_or(0, |l| rc + l.len() * size_of::<(u64, super::Listener)>());
    let name = node.name.as_ref().map_or(0, |n| rc + n.len());
    size_of::<Option<super::Node>>() + value + links + listeners + name
}

fn key_id(key: Key) -> u64 {
    (u64::from(key.generation) << 32) | u64::from(key.index)
}

fn owner_id(owner: &OwnerRef) -> u64 {
    Rc::as_ptr(owner) as usize as u64
}

impl Runtime {
    /// Lists a new root owner for [`inspect`].
    pub(super) fn note_root(&mut self, owner: &OwnerRef) {
        if self.roots.len() >= self.roots_compact_at.max(64) {
            self.roots.retain(|w| w.strong_count() > 0);
            self.roots_compact_at = self.roots.len().saturating_mul(2);
        }
        self.roots.push(Rc::downgrade(owner));
    }
}

/// The live nodes and owners of this thread's graph, for diagnostics.
///
/// Part of the `inspector` feature: a build without it carries none of the
/// bookkeeping (the place of each owner, the list of roots, the causality
/// hooks).
///
/// Reads only; an owner being changed right now (a call from inside a
/// cleanup) is left out.
/// ```
/// use iron_engine_core::core::graph::{inspect, Computed, NodeKind, Owner, Signal};
///
/// let owner = Owner::new();
/// let (count, double) = owner.run(|| {
///     let count = Signal::new(2);
///     (count, Computed::new(move || count.get() * 2))
/// });
/// assert_eq!(double.get(), 4);
/// let graph = inspect();
/// let signal = graph.nodes.iter().find(|n| n.id == count.id()).expect("listed");
/// assert_eq!(signal.kind, NodeKind::Signal);
/// assert_eq!(signal.observers.len(), 1);
/// assert!(graph.owners.iter().any(|o| Some(o.id) == signal.owner));
/// ```
pub fn inspect() -> GraphInspection {
    with_rt(|rt| {
        let mut owners = Vec::new();
        let mut owner_of: HashMap<Key, u64> = HashMap::new();
        let mut seen = std::collections::HashSet::new();
        let mut stack: Vec<(OwnerRef, Option<Key>)> = rt
            .roots
            .iter()
            .filter_map(std::rc::Weak::upgrade)
            .map(|owner| (owner, None))
            .collect();
        for (index, node) in rt.nodes.iter().enumerate() {
            let Some(node) = node else { continue };
            if let Kind::Effect(effect) = &node.kind {
                if let Some(owner) = &effect.owner {
                    let key = Key {
                        index: index as u32,
                        generation: node.generation,
                    };
                    stack.push((owner.clone(), Some(key)));
                }
            }
        }
        while let Some((owner, effect)) = stack.pop() {
            let id = owner_id(&owner);
            if !seen.insert(id) {
                continue;
            }
            let Ok(data) = owner.try_borrow() else {
                continue;
            };
            for key in &data.nodes {
                owner_of.insert(*key, id);
            }
            for child in &data.children {
                stack.push((child.clone(), None));
            }
            owners.push(OwnerInfo {
                id,
                parent: data
                    .parent
                    .as_ref()
                    .and_then(std::rc::Weak::upgrade)
                    .map(|p| owner_id(&p)),
                effect: effect.map(key_id),
                created: data.created,
                depth: data.depth,
                nodes: data.nodes.iter().copied().map(key_id).collect(),
                children: data.children.len(),
                cleanups: data.cleanups.len(),
                contexts: data.contexts.len(),
            });
        }
        let nodes = rt
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                let node = node.as_ref()?;
                let key = Key {
                    index: index as u32,
                    generation: node.generation,
                };
                Some(NodeInfo {
                    id: key_id(key),
                    kind: NodeKind::of(&node.kind),
                    state: match node.state {
                        State::Clean => "clean",
                        State::Check => "check",
                        State::Dirty => "dirty",
                    },
                    name: node.name.as_ref().map(|n| n.to_string()),
                    created: node.created,
                    sources: node.sources.iter().copied().map(key_id).collect(),
                    observers: node.observers.iter().copied().map(key_id).collect(),
                    listeners: node.listeners.as_ref().map_or(0, |l| l.len()),
                    owner: owner_of.get(&key).copied(),
                    bytes: node_bytes(node),
                })
            })
            .collect();
        GraphInspection {
            nodes,
            owners,
            pending_effects: rt.pending_effects.len,
        }
    })
}

/// What a recording keeps of one node. Label fields are copied at first
/// sight, so a node disposed during the recording still has a name.
struct Traced {
    kind: NodeKind,
    name: Option<Rc<str>>,
    created: Here,
    writes: u32,
    runs: u32,
    unchanged: u32,
    overwritten: u32,
    reruns: u32,
    /// Sequence number of the last write, or of the last run that changed
    /// the value.
    last_change: u64,
    /// Sequence number at the end of the last run.
    last_run: u64,
    /// The last write was read by a run or delivered to a listener.
    consumed: bool,
    /// Signals at the root of the last change (the node itself for a signal).
    roots: Vec<Key>,
    /// Roots of the run in progress.
    pending_roots: Vec<Key>,
    last_flush: u32,
    /// Sequence number of this node's last run event.
    last_event: u64,
}

struct RunEvent {
    seq: u64,
    node: Key,
    causes: Vec<Key>,
    roots: Vec<Key>,
    changed: Option<bool>,
    first: bool,
}

enum Event {
    Write {
        seq: u64,
        node: Key,
        listeners: usize,
        operation: u64,
    },
    Run(RunEvent),
    Frame {
        seq: u64,
        index: u64,
    },
}

/// The recording of [`set_causality`].
#[derive(Default)]
pub(super) struct Trace {
    seq: u64,
    writes: u64,
    computed_runs: u64,
    effect_runs: u64,
    unchanged: u64,
    overwritten: u64,
    reruns: u64,
    dropped: u64,
    /// The last operation made before this recording started.
    operations_after: u64,
    /// Frames ended since the recording started.
    frames: u64,
    /// `seq` at the last frame mark, to leave idle frames out.
    frame_seq: u64,
    nodes: HashMap<Key, Traced>,
    /// Runs of a node (second key) at the root of which a signal (first) was.
    links: HashMap<(Key, Key), u32>,
    events: VecDeque<Event>,
}

impl Trace {
    fn next(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }
    fn push(&mut self, event: Event) {
        if self.events.len() >= EVENT_CAPACITY {
            self.events.pop_front();
            self.dropped += 1;
        }
        self.events.push_back(event);
    }
    /// The record of `key`, made from `node` at first sight (`None` past the
    /// capacity).
    fn entry(&mut self, key: Key, node: &Node) -> Option<&mut Traced> {
        if !self.nodes.contains_key(&key) && self.nodes.len() >= TRACE_CAPACITY {
            return None;
        }
        Some(self.nodes.entry(key).or_insert_with(|| Traced {
            kind: NodeKind::of(&node.kind),
            name: node.name.clone(),
            created: node.created,
            writes: 0,
            runs: 0,
            unchanged: 0,
            overwritten: 0,
            reruns: 0,
            last_change: 0,
            last_run: 0,
            consumed: true,
            roots: Vec::new(),
            pending_roots: Vec::new(),
            last_flush: 0,
            last_event: 0,
        }))
    }
}

fn push_root(roots: &mut Vec<Key>, key: Key) {
    if roots.len() < ROOT_CAPACITY && !roots.contains(&key) {
        roots.push(key);
    }
}

impl Runtime {
    /// An observed write of `key` (`listeners` run right after it).
    #[cold]
    pub(super) fn trace_write(&mut self, key: Key, listeners: usize) {
        let Some(mut trace) = self.trace.take() else {
            return;
        };
        let seq = trace.next();
        trace.writes += 1;
        let mut overwritten = false;
        if let Some(node) = self.node(key) {
            if let Some(entry) = trace.entry(key, node) {
                overwritten = entry.writes > 0 && !entry.consumed;
                entry.overwritten += u32::from(overwritten);
                entry.writes += 1;
                entry.last_change = seq;
                // A listener reads the write at once.
                entry.consumed = listeners > 0;
            }
        }
        trace.overwritten += u64::from(overwritten);
        // The operation whose work runs now on this thread: an answer being
        // applied, a job posted by a worker, the user's input.
        let operation = iron_engine_runtime::conductor::operation::current();
        iron_engine_runtime::conductor::operation::applied(operation);
        trace.push(Event::Write {
            seq,
            node: key,
            listeners,
            operation,
        });
        self.trace = Some(trace);
    }
    /// A computed or effect is about to run: which sources made it.
    #[cold]
    pub(super) fn trace_run(&mut self, key: Key) {
        let Some(mut trace) = self.trace.take() else {
            return;
        };
        let seq = trace.next();
        let epoch = self.flush_epoch;
        let flushing = self.flushing;
        if let Some(node) = self.node(key) {
            let is_effect = matches!(node.kind, Kind::Effect(_));
            if is_effect {
                trace.effect_runs += 1;
            } else {
                trace.computed_runs += 1;
            }
            let last_run = trace.nodes.get(&key).map_or(0, |e| e.last_run);
            let mut causes = Vec::new();
            let mut roots = Vec::new();
            for source in &node.sources {
                let Some(from) = trace.nodes.get_mut(source) else {
                    continue;
                };
                if from.last_change <= last_run {
                    continue;
                }
                from.consumed = true;
                causes.push(*source);
                if from.kind == NodeKind::Signal {
                    push_root(&mut roots, *source);
                } else {
                    for root in &from.roots {
                        push_root(&mut roots, *root);
                    }
                }
            }
            for root in &roots {
                if let Some(signal) = trace.nodes.get_mut(root) {
                    signal.consumed = true;
                }
                if trace.links.len() < TRACE_CAPACITY || trace.links.contains_key(&(*root, key)) {
                    *trace.links.entry((*root, key)).or_insert(0) += 1;
                }
            }
            let mut first = false;
            let mut rerun = false;
            if let Some(entry) = trace.entry(key, node) {
                first = entry.runs == 0 && node.sources.is_empty();
                rerun = is_effect && flushing && entry.runs > 0 && entry.last_flush == epoch;
                entry.reruns += u32::from(rerun);
                entry.runs += 1;
                entry.last_flush = epoch;
                entry.last_event = seq;
                entry.pending_roots.clone_from(&roots);
            }
            trace.reruns += u64::from(rerun);
            trace.push(Event::Run(RunEvent {
                seq,
                node: key,
                causes,
                roots,
                changed: None,
                first,
            }));
        }
        self.trace = Some(trace);
    }
    /// The run of `key` ended; `changed` is what a computed did to its value.
    #[cold]
    pub(super) fn trace_end(&mut self, key: Key, changed: Option<bool>) {
        let Some(trace) = self.trace.as_deref_mut() else {
            return;
        };
        let seq = trace.next();
        let Some(entry) = trace.nodes.get_mut(&key) else {
            return;
        };
        // What ran inside this run (a computed read by it) is not a cause of
        // the next one.
        entry.last_run = seq;
        let event = entry.last_event;
        match changed {
            Some(true) => {
                entry.last_change = seq;
                entry.roots = std::mem::take(&mut entry.pending_roots);
            }
            Some(false) => {
                entry.unchanged += 1;
                trace.unchanged += 1;
            }
            None => {}
        }
        if changed.is_some() {
            let found = trace.events.iter_mut().rev().find_map(|e| match e {
                Event::Run(run) if run.seq == event => Some(run),
                _ => None,
            });
            if let Some(run) = found {
                run.changed = changed;
            }
        }
    }
}

/// Starts (`true`) or ends (`false`) the causality recording of this thread.
/// Starting empties a previous recording; ending keeps nothing.
///
/// While on, every observed write and every run of a computed or effect is
/// noted (see the module docs for the cost while off).
pub fn set_causality(on: bool) {
    let dropped = RUNTIME
        .try_with(|rt| {
            let mut rt = rt.try_borrow_mut().ok()?;
            let after = crate::core::operation::set_recording(rt.trace.is_some(), on);
            let mut trace: Option<Box<Trace>> = on.then(Box::default);
            if let Some(trace) = trace.as_deref_mut() {
                trace.operations_after = after;
            }
            std::mem::replace(&mut rt.trace, trace)
        })
        .ok()
        .flatten();
    // Outside the runtime borrow: the recording holds names (`Rc<str>`).
    drop(dropped);
}

/// Marks the end of a frame in the recording, when one is on. The host
/// calls it after presenting; a frame in which nothing was written or ran
/// is counted but leaves no event.
pub fn note_frame() {
    let _ = RUNTIME.try_with(|rt| {
        let Ok(mut rt) = rt.try_borrow_mut() else {
            return;
        };
        let Some(trace) = rt.trace.as_deref_mut() else {
            return;
        };
        trace.frames += 1;
        if trace.seq != trace.frame_seq {
            let seq = trace.next();
            let index = trace.frames;
            trace.push(Event::Frame { seq, index });
            trace.frame_seq = seq;
        }
    });
}

/// Whether [`set_causality`] is on for this thread.
pub fn causality() -> bool {
    RUNTIME
        .try_with(|rt| rt.try_borrow().is_ok_and(|rt| rt.trace.is_some()))
        .unwrap_or(false)
}

/// One node a recording saw.
#[derive(Debug, Clone)]
pub struct TracedNode {
    /// The node's identity (what [`Signal::id`] gives).
    pub id: u64,
    /// Signal, computed or effect.
    pub kind: NodeKind,
    /// Name of a [`Signal::named`] signal.
    pub name: Option<String>,
    /// Where the node was created.
    pub created: &'static Location<'static>,
    /// Observed writes (signals).
    pub writes: u32,
    /// Runs (computeds and effects).
    pub runs: u32,
    /// Runs of a computed that gave a value equal to the one it had.
    pub unchanged: u32,
    /// Writes replaced by another write before anything read them.
    pub overwritten: u32,
    /// Runs of an effect beyond the first in the same flush.
    pub reruns: u32,
}

/// How many runs of `target` had the signal `root` at the start of the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CausalLink {
    /// The signal written.
    pub root: u64,
    /// The computed or effect that ran.
    pub target: u64,
    /// How many of its runs.
    pub runs: u32,
}

/// One step of a recording, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CausalEvent {
    /// A signal was written and someone depended on it.
    Write {
        /// Order within the recording.
        seq: u64,
        /// The signal.
        node: u64,
        /// Listeners called right after.
        listeners: usize,
        /// The operation whose answer made this write
        /// ([`operations`](crate::core::operation::operations)); `None` for
        /// a write made directly on the UI thread.
        operation: Option<u64>,
    },
    /// A frame ended: the events before it, back to the previous mark, are
    /// what that frame shows.
    Frame {
        /// Order within the recording.
        seq: u64,
        /// Frames ended since the recording started, idle ones included.
        index: u64,
    },
    /// A computed or effect ran.
    Run {
        /// Order within the recording.
        seq: u64,
        /// The computed or effect.
        node: u64,
        /// The sources that had changed since its last run.
        causes: Vec<u64>,
        /// The signals at the root of those changes.
        roots: Vec<u64>,
        /// For a computed, whether the value changed (`None` for an effect,
        /// and for a run that panicked).
        changed: Option<bool>,
        /// The first run of the node (it has no cause).
        first: bool,
    },
}

/// What a causality recording holds ([`causality_report`]).
#[derive(Debug, Clone, Default)]
pub struct CausalityReport {
    /// Observed writes.
    pub writes: u64,
    /// Runs of computeds.
    pub computed_runs: u64,
    /// Runs of effects.
    pub effect_runs: u64,
    /// Runs of computeds that gave an equal value.
    pub unchanged_recomputes: u64,
    /// Writes replaced before anything read them.
    pub overwritten_writes: u64,
    /// Runs of effects beyond the first in one flush.
    pub same_flush_reruns: u64,
    /// Events that no longer fit in [`events`](Self::events).
    pub events_dropped: u64,
    /// The number of the last operation made before the recording started:
    /// [`operations`](crate::core::operation::operations) of this number
    /// gives the ones of this recording.
    pub operations_after: u64,
    /// The nodes seen, most active first.
    pub nodes: Vec<TracedNode>,
    /// Signal to run, most runs first.
    pub links: Vec<CausalLink>,
    /// The last events, oldest first.
    pub events: Vec<CausalEvent>,
}

/// Reads the recording of [`set_causality`] without ending it: totals, the
/// nodes seen, which signal led to which run and the last `max_events`
/// events. `None` while the recording is off.
/// ```
/// use iron_engine_core::core::graph::{causality_report, set_causality, Computed, Effect, Signal};
///
/// let price = Signal::new(10);
/// let expensive = Computed::new(move || price.get() > 100);
/// let _label = Effect::new(move || { let _ = expensive.get(); });
/// set_causality(true);
/// price.set(20); // still not expensive: the computed runs, the effect does not
/// let report = causality_report(16).expect("recording");
/// set_causality(false);
/// assert_eq!((report.writes, report.computed_runs, report.effect_runs), (1, 1, 0));
/// assert_eq!(report.unchanged_recomputes, 1);
/// ```
pub fn causality_report(max_events: usize) -> Option<CausalityReport> {
    with_rt(|rt| {
        let trace = rt.trace.as_deref()?;
        let mut nodes: Vec<TracedNode> = trace
            .nodes
            .iter()
            .map(|(key, t)| TracedNode {
                id: key_id(*key),
                kind: t.kind,
                name: t.name.as_ref().map(|n| n.to_string()),
                created: t.created,
                writes: t.writes,
                runs: t.runs,
                unchanged: t.unchanged,
                overwritten: t.overwritten,
                reruns: t.reruns,
            })
            .collect();
        nodes.sort_by(|a, b| {
            (b.writes + b.runs)
                .cmp(&(a.writes + a.runs))
                .then(a.id.cmp(&b.id))
        });
        let mut links: Vec<CausalLink> = trace
            .links
            .iter()
            .map(|((root, target), runs)| CausalLink {
                root: key_id(*root),
                target: key_id(*target),
                runs: *runs,
            })
            .collect();
        links.sort_by(|a, b| {
            b.runs
                .cmp(&a.runs)
                .then(a.root.cmp(&b.root))
                .then(a.target.cmp(&b.target))
        });
        let skip = trace.events.len().saturating_sub(max_events);
        let events = trace
            .events
            .iter()
            .skip(skip)
            .map(|event| match event {
                Event::Write {
                    seq,
                    node,
                    listeners,
                    operation,
                } => CausalEvent::Write {
                    seq: *seq,
                    node: key_id(*node),
                    listeners: *listeners,
                    operation: (*operation != 0).then_some(*operation),
                },
                Event::Frame { seq, index } => CausalEvent::Frame {
                    seq: *seq,
                    index: *index,
                },
                Event::Run(run) => CausalEvent::Run {
                    seq: run.seq,
                    node: key_id(run.node),
                    causes: run.causes.iter().copied().map(key_id).collect(),
                    roots: run.roots.iter().copied().map(key_id).collect(),
                    changed: run.changed,
                    first: run.first,
                },
            })
            .collect();
        Some(CausalityReport {
            writes: trace.writes,
            computed_runs: trace.computed_runs,
            effect_runs: trace.effect_runs,
            unchanged_recomputes: trace.unchanged,
            overwritten_writes: trace.overwritten,
            same_flush_reruns: trace.reruns,
            events_dropped: trace.dropped + skip as u64,
            operations_after: trace.operations_after,
            nodes,
            links,
            events,
        })
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn inspect_lists_nodes_with_links_and_owners() {
        let owner = Owner::new();
        let (count, double, effect) = owner.run(|| {
            let count = Signal::new(1);
            let double = Computed::new(move || count.get() * 2);
            let effect = Effect::new(move || {
                let _ = double.get();
            });
            (count, double, effect)
        });
        let graph = inspect();
        let signal = graph
            .nodes
            .iter()
            .find(|n| n.id == count.id())
            .expect("the signal is listed");
        assert_eq!(signal.kind, NodeKind::Signal);
        assert!(signal.created.file().ends_with("inspect.rs"));
        let computed = graph
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::Computed && n.sources == [count.id()])
            .expect("the computed reads the signal");
        assert_eq!(signal.observers, [computed.id]);
        assert_eq!(computed.observers.len(), 1, "the effect reads the computed");
        let listed = graph
            .owners
            .iter()
            .find(|o| Some(o.id) == signal.owner)
            .expect("the owner is listed");
        assert_eq!(listed.nodes.len(), 3);
        assert_eq!(listed.depth, 0);
        assert!(listed
            .created
            .is_some_and(|at| at.file().ends_with("inspect.rs")));
        let _ = (double, effect);
        drop(owner);
        assert!(inspect().nodes.iter().all(|n| n.id != count.id()));
    }

    #[test]
    fn child_owners_and_effect_owners_are_listed_with_their_parent() {
        let root = Owner::new();
        let child = root.child();
        let inner = child.run(|| Signal::new(0));
        let trigger = root.run(|| Signal::new(0));
        let effect = root.run(|| {
            Effect::new(move || {
                let _ = trigger.get();
                // Created by the run: owned by the effect's own owner.
                let _made = Signal::new(1);
            })
        });
        let graph = inspect();
        let child_info = graph
            .owners
            .iter()
            .find(|o| o.nodes == [inner.id()])
            .expect("the child owner is listed");
        let root_info = graph
            .owners
            .iter()
            .find(|o| Some(o.id) == child_info.parent)
            .expect("its parent is the root");
        assert_eq!((root_info.depth, child_info.depth), (0, 1));
        assert_eq!(root_info.children, 1);
        assert!(
            graph
                .owners
                .iter()
                .any(|o| o.effect.is_some() && o.nodes.len() == 1),
            "the effect's owner holds what its run created"
        );
        let _ = effect;
    }

    #[test]
    fn a_node_created_with_no_owner_has_none() {
        let loose = Signal::new_unscoped(7);
        let graph = inspect();
        let info = graph
            .nodes
            .iter()
            .find(|n| n.id == loose.id())
            .expect("listed");
        assert_eq!(info.owner, None);
        loose.dispose();
    }

    #[test]
    fn dead_roots_leave_the_list() {
        for _ in 0..1000 {
            drop(Owner::new());
        }
        let kept = with_rt(|rt| rt.roots.len());
        assert!(kept <= 130, "{kept} dead roots kept");
    }

    #[test]
    fn a_recording_names_the_write_behind_each_run() {
        let owner = Owner::new();
        owner.run(|| {
            let a = Signal::new(1);
            let b = Signal::new(10);
            let sum = Computed::new(move || a.get() + b.get());
            let big = Computed::new(move || sum.get() > 100);
            let runs = Rc::new(Cell::new(0));
            let seen = runs.clone();
            let _effect = Effect::new(move || {
                let _ = big.get();
                seen.set(seen.get() + 1);
            });
            set_causality(true);
            a.set(2);
            let report = causality_report(64).expect("recording");
            assert_eq!(report.writes, 1);
            assert_eq!(report.computed_runs, 2, "sum and big ran");
            assert_eq!(report.effect_runs, 0, "big did not change");
            assert_eq!(report.unchanged_recomputes, 1);
            let ran: Vec<&CausalEvent> = report
                .events
                .iter()
                .filter(|e| matches!(e, CausalEvent::Run { .. }))
                .collect();
            let [CausalEvent::Run {
                causes,
                roots,
                changed,
                ..
            }, CausalEvent::Run {
                roots: big_roots,
                changed: big_changed,
                ..
            }] = ran[..]
            else {
                panic!("two runs expected: {ran:?}");
            };
            assert_eq!(
                (causes.as_slice(), roots.as_slice()),
                (&[a.id()][..], &[a.id()][..])
            );
            assert_eq!(*changed, Some(true));
            assert_eq!(big_roots.as_slice(), [a.id()], "the root goes through sum");
            assert_eq!(*big_changed, Some(false));
            assert!(report.links.iter().any(|l| l.root == a.id() && l.runs == 1));

            b.set(1000);
            let report = causality_report(64).expect("recording");
            assert_eq!(report.effect_runs, 1, "now big changed");
            let last = report.events.last().expect("events");
            let CausalEvent::Run { roots, .. } = last else {
                panic!("the effect ran last: {last:?}");
            };
            assert_eq!(roots.as_slice(), [b.id()], "only b is behind this run");
            set_causality(false);
            assert_eq!(runs.get(), 2);
        });
        assert!(causality_report(1).is_none());
    }

    #[test]
    fn a_write_replaced_before_it_is_read_is_counted() {
        let owner = Owner::new();
        owner.run(|| {
            let value = Signal::new(0);
            let _effect = Effect::new(move || {
                let _ = value.get();
            });
            set_causality(true);
            batch(|| {
                value.set(1);
                value.set(2);
                value.set(3);
            });
            let report = causality_report(16).expect("recording");
            set_causality(false);
            assert_eq!(report.writes, 3);
            assert_eq!(report.effect_runs, 1);
            assert_eq!(report.overwritten_writes, 2);
            let signal = report
                .nodes
                .iter()
                .find(|n| n.id == value.id())
                .expect("seen");
            assert_eq!((signal.writes, signal.overwritten), (3, 2));
        });
    }

    #[test]
    fn an_effect_that_runs_twice_in_one_flush_is_counted() {
        let owner = Owner::new();
        owner.run(|| {
            let source = Signal::new(0);
            let echo = Signal::new(0);
            // Writes what it reads into a signal it also reads: one more run.
            let _effect = Effect::new(move || {
                let now = source.get();
                if echo.get() != now {
                    echo.set(now);
                }
            });
            set_causality(true);
            source.set(5);
            let report = causality_report(16).expect("recording");
            set_causality(false);
            assert_eq!(report.effect_runs, 2);
            assert_eq!(report.same_flush_reruns, 1);
        });
    }

    #[test]
    fn events_are_bounded_and_the_drop_is_counted() {
        let owner = Owner::new();
        owner.run(|| {
            let value = Signal::new(0_u32);
            let _effect = Effect::new(move || {
                let _ = value.get();
            });
            set_causality(true);
            for step in 0..EVENT_CAPACITY as u32 {
                value.set(step);
            }
            let report = causality_report(8).expect("recording");
            set_causality(false);
            assert_eq!(report.writes, EVENT_CAPACITY as u64);
            assert_eq!(report.events.len(), 8);
            assert_eq!(
                report.events_dropped,
                (2 * EVENT_CAPACITY - 8) as u64,
                "a write and a run per step, 8 shown"
            );
        });
    }

    #[test]
    fn off_records_nothing_and_on_starts_empty() {
        let value = Signal::new_unscoped(0);
        let effect = Effect::new(move || {
            let _ = value.get();
        });
        set_causality(true);
        value.set(1);
        set_causality(false);
        assert!(!causality());
        value.set(2);
        set_causality(true);
        let report = causality_report(8).expect("recording");
        set_causality(false);
        assert_eq!((report.writes, report.events.len()), (0, 0));
        effect.dispose();
        value.dispose();
    }
}
