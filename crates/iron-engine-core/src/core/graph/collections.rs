//! Keyed reactive collections. A [`ListSignal`] or [`MapSignal`] is
//! observed at two levels:
//!
//! * **structure** (length, order, which keys exist): `len`, `keys`,
//!   `index_of`, reading by index;
//! * **item**, by key: `with_key`, `get_key`, `contains_key`. Changing one
//!   item wakes only the readers of that key, not the readers of the others
//!   nor of the structure.
//!
//! The node of an item exists only while something reads that key inside a
//! computed or an effect, so a list of 10 000 items with 20 rows on screen
//! has about 20 item nodes. Every change is also written to a numbered log:
//! [`ListSignal::changes_since`] returns what changed after a revision (or
//! `Reset` when the log no longer has it), so a view applies only that.

use super::{batch, is_tracking, with_rt, Owner, Signal};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::rc::Rc;

/// Changes kept by a collection's log; a reader further behind gets `Reset`.
pub const CHANGE_LOG_CAPACITY: usize = 256;

/// The per-key nodes of a collection, created on tracked reads and pruned
/// when they have no observers left.
struct KeyNodes<K> {
    owner: Owner,
    nodes: RefCell<HashMap<K, Signal<()>>>,
    prune_at: Cell<usize>,
}

impl<K: Eq + Hash + Clone> KeyNodes<K> {
    fn new() -> Self {
        Self {
            owner: Owner::new(),
            nodes: RefCell::new(HashMap::new()),
            prune_at: Cell::new(64),
        }
    }
    /// Records a dependency of the current observer on `key` (nothing outside
    /// a computed or effect).
    fn track(&self, key: &K) {
        if !is_tracking() {
            return;
        }
        let existing = self.nodes.borrow().get(key).copied();
        let node = match existing {
            Some(node) => node,
            None => {
                // Pruned before the new node exists: it has no observer yet.
                self.prune();
                let node = Signal::new_in(&self.owner, ());
                self.nodes.borrow_mut().insert(key.clone(), node);
                node
            }
        };
        node.track();
    }
    /// Wakes the readers of `key`, if any.
    fn notify(&self, key: &K) {
        let node = self.nodes.borrow().get(key).copied();
        if let Some(node) = node {
            node.notify();
        }
    }
    fn notify_all(&self) {
        let nodes: Vec<Signal<()>> = self.nodes.borrow().values().copied().collect();
        for node in nodes {
            node.notify();
        }
    }
    /// Drops the node of a key that left the collection, unless a reader
    /// still watches it (it re-ran on the notification and waits for the key
    /// to come back; the pruning frees it once nobody does).
    fn forget_if_idle(&self, key: &K) {
        let idle = self
            .nodes
            .borrow()
            .get(key)
            .is_some_and(|node| node.observer_count() == 0);
        if idle {
            self.forget(key);
        }
    }
    /// Drops the node of `key`.
    fn forget(&self, key: &K) {
        let node = self.nodes.borrow_mut().remove(key);
        if let Some(node) = node {
            node.dispose();
        }
    }
    /// Frees the nodes nobody observes once the map doubled since the last
    /// pruning (readers that went away leave nodes behind).
    fn prune(&self) {
        let len = self.nodes.borrow().len();
        if len <= self.prune_at.get() {
            return;
        }
        let idle: Vec<K> = self
            .nodes
            .borrow()
            .iter()
            .filter(|(_, node)| node.observer_count() == 0)
            .map(|(key, _)| key.clone())
            .collect();
        for key in &idle {
            self.forget(key);
        }
        let left = self.nodes.borrow().len();
        self.prune_at.set((left * 2).max(64));
    }
    fn len(&self) -> usize {
        self.nodes.borrow().len()
    }
}

/// A numbered log of patches.
struct ChangeLog<P> {
    revision: Cell<u64>,
    entries: RefCell<VecDeque<(u64, P)>>,
}

impl<P: Clone> ChangeLog<P> {
    fn new() -> Self {
        Self {
            revision: Cell::new(0),
            entries: RefCell::new(VecDeque::new()),
        }
    }
    fn push(&self, patch: P) {
        let revision = self.revision.get() + 1;
        self.revision.set(revision);
        let mut entries = self.entries.borrow_mut();
        if entries.len() == CHANGE_LOG_CAPACITY {
            entries.pop_front();
        }
        entries.push_back((revision, patch));
    }
    /// Patches after `since`, or `None` when the log no longer has them all.
    fn since(&self, since: u64) -> Option<Vec<P>> {
        let now = self.revision.get();
        if since >= now {
            return Some(Vec::new());
        }
        let entries = self.entries.borrow();
        let oldest = entries.front().map_or(now + 1, |(r, _)| *r);
        if since + 1 < oldest {
            return None;
        }
        Some(
            entries
                .iter()
                .filter(|(r, _)| *r > since)
                .map(|(_, p)| p.clone())
                .collect(),
        )
    }
}

/// What changed in a collection after a revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Changes<P> {
    /// The changes, in order (empty: nothing changed).
    Patches(Vec<P>),
    /// Too far behind (or the whole collection was replaced): read it again.
    Reset,
}

/// One change of a [`ListSignal`]. Indices are those of the list right
/// after the previous patch was applied, so patches apply in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListPatch {
    /// `count` items were inserted at `index`.
    Insert {
        /// First new position.
        index: usize,
        /// How many.
        count: usize,
    },
    /// `count` items were removed from `index`.
    Remove {
        /// First removed position.
        index: usize,
        /// How many.
        count: usize,
    },
    /// The item at `from` moved to `to` (its position after the move).
    Move {
        /// Old position.
        from: usize,
        /// New position.
        to: usize,
    },
    /// The item at `index`, with key `key`, changed in place.
    Update {
        /// Its position.
        index: usize,
        /// Its key.
        key: u64,
    },
    /// The whole list was replaced or cleared.
    Reset,
}

struct ListInner<T> {
    items: RefCell<Vec<T>>,
    key_of: Box<dyn Fn(&T) -> u64>,
    /// Key to position, rebuilt on demand after a structural change.
    positions: RefCell<Option<HashMap<u64, usize>>>,
    structure: Signal<()>,
    /// The revision: set on every change, so a `Bind` sees a new value.
    any: Signal<u64>,
    items_nodes: KeyNodes<u64>,
    log: ChangeLog<ListPatch>,
}

/// A list whose items have stable keys, observed by structure and by key
/// (see the module). Cloning shares the list; it lives while a clone does.
///
/// Keys must be unique: with a repeated key, key lookups find the first item
/// that has it (debug builds print a warning).
/// ```
/// use iron_engine_core::core::graph::{Effect, ListSignal};
/// use std::{cell::Cell, rc::Rc};
///
/// #[derive(Clone)]
/// struct Task { id: u64, done: bool }
///
/// let tasks = ListSignal::new(
///     (0..10_000).map(|id| Task { id, done: false }).collect(),
///     |t: &Task| t.id,
/// );
/// let runs = Rc::new(Cell::new(0));
/// let r = runs.clone();
/// let list = tasks.clone();
/// let _row = Effect::new(move || {
///     list.with_key(42, |t| t.done);
///     r.set(r.get() + 1);
/// });
/// tasks.update_key(7, |t| t.done = true); // another item: the row does not run
/// assert_eq!(runs.get(), 1);
/// tasks.update_key(42, |t| t.done = true);
/// assert_eq!(runs.get(), 2);
/// ```
pub struct ListSignal<T: 'static> {
    inner: Rc<ListInner<T>>,
}

impl<T: 'static> Clone for ListSignal<T> {
    fn clone(&self) -> Self {
        Self {
            inner: Rc::clone(&self.inner),
        }
    }
}

impl<T: 'static> std::fmt::Debug for ListSignal<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ListSignal")
            .field("len", &self.inner.items.try_borrow().map(|i| i.len()).ok())
            .field("revision", &self.inner.log.revision.get())
            .finish()
    }
}

impl<T: 'static> ListSignal<T> {
    /// A list of `items`, keyed by `key`.
    pub fn new(items: Vec<T>, key: impl Fn(&T) -> u64 + 'static) -> Self {
        // Owned by the list (freed in its `Drop`), not by the current owner.
        let structure = Signal::new_unscoped(());
        let any = Signal::new_unscoped(0_u64);
        let list = Self {
            inner: Rc::new(ListInner {
                items: RefCell::new(items),
                key_of: Box::new(key),
                positions: RefCell::new(None),
                structure,
                any,
                items_nodes: KeyNodes::new(),
                log: ChangeLog::new(),
            }),
        };
        list.warn_duplicates();
        list
    }

    // ------------------------------------------------------------- reads

    /// Number of items (tracks the structure).
    pub fn len(&self) -> usize {
        self.inner.structure.track();
        self.inner.items.try_borrow().map_or(0, |i| i.len())
    }
    /// True when the list is empty (tracks the structure).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// The keys, in order (tracks the structure).
    pub fn keys(&self) -> Vec<u64> {
        self.inner.structure.track();
        self.inner
            .items
            .try_borrow()
            .map(|items| items.iter().map(|t| (self.inner.key_of)(t)).collect())
            .unwrap_or_default()
    }
    /// Key of the item at `index` (tracks the structure).
    pub fn key_at(&self, index: usize) -> Option<u64> {
        self.inner.structure.track();
        let items = self.inner.items.try_borrow().ok()?;
        items.get(index).map(|t| (self.inner.key_of)(t))
    }
    /// Position of `key` (tracks the structure).
    pub fn index_of(&self, key: u64) -> Option<usize> {
        self.inner.structure.track();
        self.position(key)
    }
    /// Runs `f` on the item with `key`; `None` when no item has it. Tracks
    /// only that key: other items and the order do not wake the reader,
    /// while the item changing, appearing or leaving does.
    pub fn with_key<R>(&self, key: u64, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.inner.items_nodes.track(&key);
        let index = self.position(key)?;
        let items = self.inner.items.try_borrow().ok()?;
        items.get(index).map(f)
    }
    /// True when an item has `key` (tracks only that key).
    pub fn contains_key(&self, key: u64) -> bool {
        self.inner.items_nodes.track(&key);
        self.position(key).is_some()
    }
    /// Runs `f` on the item at `index` (tracks the structure and that item).
    pub fn with_index<R>(&self, index: usize, f: impl FnOnce(&T) -> R) -> Option<R> {
        let key = self.key_at(index)?;
        self.inner.items_nodes.track(&key);
        let items = self.inner.items.try_borrow().ok()?;
        items.get(index).map(f)
    }
    /// Runs `f` on all the items (tracks every change).
    pub fn with<R>(&self, f: impl FnOnce(&[T]) -> R) -> Option<R> {
        self.inner.any.track_any();
        let items = self.inner.items.try_borrow().ok()?;
        Some(f(&items))
    }
    /// Revision of the list: grows by one per change (not tracked).
    pub fn revision(&self) -> u64 {
        self.inner.log.revision.get()
    }
    /// What changed after `revision` (not tracked), and the current
    /// revision. A view keeps the returned revision for its next call.
    pub fn changes_since(&self, revision: u64) -> (u64, Changes<ListPatch>) {
        let now = self.inner.log.revision.get();
        let changes = match self.inner.log.since(revision) {
            Some(patches) if !patches.contains(&ListPatch::Reset) => Changes::Patches(patches),
            _ => Changes::Reset,
        };
        (now, changes)
    }
    /// A signal that changes with the structure (insert, remove, move,
    /// reset), for a widget that must wake on it.
    pub fn structure_signal(&self) -> Signal<()> {
        self.inner.structure
    }
    /// The revision as a signal: its value changes with every change of the
    /// list, so a `Bind` on it wakes a widget (a list view) once per batch.
    pub fn revision_signal(&self) -> Signal<u64> {
        self.inner.any
    }
    /// Item nodes alive now (tracked keys), for tests and diagnostics.
    pub fn tracked_keys(&self) -> usize {
        self.inner.items_nodes.len()
    }

    // ------------------------------------------------------------ writes

    /// Appends `item`.
    pub fn push(&self, item: T) {
        let len = self.inner.items.try_borrow().map_or(0, |i| i.len());
        self.insert(len, item);
    }
    /// Inserts `item` at `index` (clamped to the length).
    pub fn insert(&self, index: usize, item: T) {
        let key = (self.inner.key_of)(&item);
        let index = {
            let Ok(mut items) = self.inner.items.try_borrow_mut() else {
                return;
            };
            let index = index.min(items.len());
            items.insert(index, item);
            index
        };
        self.structural(ListPatch::Insert { index, count: 1 }, &[key]);
    }
    /// Appends all of `items`.
    pub fn extend(&self, items: impl IntoIterator<Item = T>) {
        let (index, keys) = {
            let Ok(mut list) = self.inner.items.try_borrow_mut() else {
                return;
            };
            let index = list.len();
            list.extend(items);
            let keys: Vec<u64> = list
                .get(index..)
                .unwrap_or_default()
                .iter()
                .map(|t| (self.inner.key_of)(t))
                .collect();
            (index, keys)
        };
        if keys.is_empty() {
            return;
        }
        self.structural(
            ListPatch::Insert {
                index,
                count: keys.len(),
            },
            &keys,
        );
    }
    /// Removes and returns the item at `index`.
    pub fn remove(&self, index: usize) -> Option<T> {
        let item = {
            let mut items = self.inner.items.try_borrow_mut().ok()?;
            if index >= items.len() {
                return None;
            }
            items.remove(index)
        };
        let key = (self.inner.key_of)(&item);
        self.structural(ListPatch::Remove { index, count: 1 }, &[key]);
        self.inner.items_nodes.forget_if_idle(&key);
        Some(item)
    }
    /// Removes and returns the item with `key`.
    pub fn remove_key(&self, key: u64) -> Option<T> {
        let index = self.position(key)?;
        self.remove(index)
    }
    /// Changes the item at `index` in place and wakes its readers (and the
    /// readers of the whole list). `f` must not change the item's key; if it
    /// does, the change is published as a reset. False when there is no such
    /// item or the list is being read or changed right now.
    pub fn update(&self, index: usize, f: impl FnOnce(&mut T)) -> bool {
        let (old, new) = {
            let Ok(mut items) = self.inner.items.try_borrow_mut() else {
                return false;
            };
            let Some(item) = items.get_mut(index) else {
                return false;
            };
            let old = (self.inner.key_of)(item);
            f(item);
            (old, (self.inner.key_of)(item))
        };
        if old != new {
            *self.inner.positions.borrow_mut() = None;
            self.inner.log.push(ListPatch::Reset);
            batch(|| {
                self.inner.structure.notify();
                self.inner.any.set(self.inner.log.revision.get());
                self.inner.items_nodes.notify(&old);
                self.inner.items_nodes.notify(&new);
            });
            self.inner.items_nodes.forget_if_idle(&old);
            return true;
        }
        self.inner.log.push(ListPatch::Update { index, key: new });
        batch(|| {
            self.inner.items_nodes.notify(&new);
            self.inner.any.set(self.inner.log.revision.get());
        });
        true
    }
    /// [`update`](Self::update) of the item with `key`.
    pub fn update_key(&self, key: u64, f: impl FnOnce(&mut T)) -> bool {
        match self.position(key) {
            Some(index) => self.update(index, f),
            None => false,
        }
    }
    /// Moves the item at `from` so it ends at `to`.
    pub fn move_item(&self, from: usize, to: usize) -> bool {
        {
            let Ok(mut items) = self.inner.items.try_borrow_mut() else {
                return false;
            };
            if from >= items.len() || to >= items.len() {
                return false;
            }
            if from == to {
                return true;
            }
            let item = items.remove(from);
            items.insert(to, item);
        }
        self.structural(ListPatch::Move { from, to }, &[]);
        true
    }
    /// Replaces all the items (a reset: every reader wakes).
    pub fn set(&self, items: Vec<T>) {
        let old = {
            let Ok(mut current) = self.inner.items.try_borrow_mut() else {
                return;
            };
            std::mem::replace(&mut *current, items)
        };
        *self.inner.positions.borrow_mut() = None;
        self.inner.log.push(ListPatch::Reset);
        batch(|| {
            self.inner.structure.notify();
            self.inner.any.set(self.inner.log.revision.get());
            self.inner.items_nodes.notify_all();
        });
        drop(old);
        self.warn_duplicates();
    }
    /// Removes every item (a reset).
    pub fn clear(&self) {
        self.set(Vec::new());
    }

    // ----------------------------------------------------------- private

    fn position(&self, key: u64) -> Option<usize> {
        if self.inner.positions.borrow().is_none() {
            let items = self.inner.items.try_borrow().ok()?;
            let mut map = HashMap::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                map.entry((self.inner.key_of)(item)).or_insert(i);
            }
            *self.inner.positions.borrow_mut() = Some(map);
        }
        self.inner
            .positions
            .borrow()
            .as_ref()
            .and_then(|m| m.get(&key).copied())
    }

    /// Logs `patch`, forgets the positions and wakes the structure, the
    /// whole-list readers and the readers of `keys` (items that came or went).
    fn structural(&self, patch: ListPatch, keys: &[u64]) {
        *self.inner.positions.borrow_mut() = None;
        self.inner.log.push(patch);
        batch(|| {
            self.inner.structure.notify();
            self.inner.any.set(self.inner.log.revision.get());
            for key in keys {
                self.inner.items_nodes.notify(key);
            }
        });
    }

    fn warn_duplicates(&self) {
        if !cfg!(debug_assertions) {
            return;
        }
        let Ok(items) = self.inner.items.try_borrow() else {
            return;
        };
        let mut seen = std::collections::HashSet::with_capacity(items.len());
        if let Some(key) = items
            .iter()
            .map(|t| (self.inner.key_of)(t))
            .find(|k| !seen.insert(*k))
        {
            eprintln!(
                "iron_engine_core::graph: ListSignal has the key {key} more than once; \
                 key lookups find the first item"
            );
        }
    }
}

impl<T: Clone + 'static> ListSignal<T> {
    /// Clone of the item with `key` (tracks only that key).
    pub fn get_key(&self, key: u64) -> Option<T> {
        self.with_key(key, T::clone)
    }
    /// Clone of the item at `index` (tracks the structure and that item).
    pub fn get(&self, index: usize) -> Option<T> {
        self.with_index(index, T::clone)
    }
    /// Clone of all the items (tracks every change).
    pub fn to_vec(&self) -> Vec<T> {
        self.with(<[T]>::to_vec).unwrap_or_default()
    }
}

impl<T> Drop for ListInner<T> {
    fn drop(&mut self) {
        self.structure.dispose();
        self.any.dispose();
    }
}

// ------------------------------------------------------------- MapSignal

/// One change of a [`MapSignal`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapPatch<K> {
    /// A new key.
    Insert(K),
    /// A key left.
    Remove(K),
    /// The value of a key changed.
    Update(K),
    /// The whole map was replaced or cleared.
    Reset,
}

struct MapInner<K, V> {
    entries: RefCell<HashMap<K, V>>,
    structure: Signal<()>,
    /// The revision: set on every change.
    any: Signal<u64>,
    nodes: KeyNodes<K>,
    log: ChangeLog<MapPatch<K>>,
}

impl<K, V> Drop for MapInner<K, V> {
    fn drop(&mut self) {
        self.structure.dispose();
        self.any.dispose();
    }
}

/// A map observed by structure (which keys exist) and by key (the value of
/// one key), with a numbered change log; see the module. Cloning shares it.
/// ```
/// use iron_engine_core::core::graph::{Computed, MapSignal};
///
/// let prices: MapSignal<&'static str, f64> = MapSignal::new();
/// prices.insert("bread", 8.5);
/// let p = prices.clone();
/// let bread = Computed::new(move || p.get(&"bread").unwrap_or(0.0));
/// assert_eq!(bread.get(), 8.5);
/// prices.insert("milk", 6.0); // another key: `bread` is not recomputed
/// prices.update(&"bread", |v| *v = 9.0);
/// assert_eq!(bread.get(), 9.0);
/// ```
pub struct MapSignal<K: 'static, V: 'static> {
    inner: Rc<MapInner<K, V>>,
}

impl<K: 'static, V: 'static> Clone for MapSignal<K, V> {
    fn clone(&self) -> Self {
        Self {
            inner: Rc::clone(&self.inner),
        }
    }
}

impl<K: 'static, V: 'static> std::fmt::Debug for MapSignal<K, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MapSignal")
            .field(
                "len",
                &self.inner.entries.try_borrow().map(|e| e.len()).ok(),
            )
            .finish()
    }
}

impl<K: Eq + Hash + Clone + 'static, V: 'static> Default for MapSignal<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Eq + Hash + Clone + 'static, V: 'static> MapSignal<K, V> {
    /// An empty map.
    pub fn new() -> Self {
        let structure = Signal::new_unscoped(());
        let any = Signal::new_unscoped(0_u64);
        Self {
            inner: Rc::new(MapInner {
                entries: RefCell::new(HashMap::new()),
                structure,
                any,
                nodes: KeyNodes::new(),
                log: ChangeLog::new(),
            }),
        }
    }

    /// Number of entries (tracks the structure).
    pub fn len(&self) -> usize {
        self.inner.structure.track();
        self.inner.entries.try_borrow().map_or(0, |e| e.len())
    }
    /// True when there are no entries (tracks the structure).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// The keys, in no particular order (tracks the structure).
    pub fn keys(&self) -> Vec<K> {
        self.inner.structure.track();
        self.inner
            .entries
            .try_borrow()
            .map(|e| e.keys().cloned().collect())
            .unwrap_or_default()
    }
    /// Runs `f` on the value of `key` (tracks only that key).
    pub fn with<R>(&self, key: &K, f: impl FnOnce(&V) -> R) -> Option<R> {
        self.inner.nodes.track(key);
        let entries = self.inner.entries.try_borrow().ok()?;
        entries.get(key).map(f)
    }
    /// True when `key` is in the map (tracks only that key).
    pub fn contains_key(&self, key: &K) -> bool {
        self.inner.nodes.track(key);
        self.inner
            .entries
            .try_borrow()
            .is_ok_and(|e| e.contains_key(key))
    }
    /// Runs `f` on the whole map (tracks every change).
    pub fn with_all<R>(&self, f: impl FnOnce(&HashMap<K, V>) -> R) -> Option<R> {
        self.inner.any.track_any();
        let entries = self.inner.entries.try_borrow().ok()?;
        Some(f(&entries))
    }
    /// Revision of the map (not tracked).
    pub fn revision(&self) -> u64 {
        self.inner.log.revision.get()
    }
    /// What changed after `revision` (not tracked), and the current revision.
    pub fn changes_since(&self, revision: u64) -> (u64, Changes<MapPatch<K>>) {
        let now = self.inner.log.revision.get();
        let changes = match self.inner.log.since(revision) {
            Some(patches) if !patches.contains(&MapPatch::Reset) => Changes::Patches(patches),
            _ => Changes::Reset,
        };
        (now, changes)
    }
    /// Key nodes alive now, for tests and diagnostics.
    pub fn tracked_keys(&self) -> usize {
        self.inner.nodes.len()
    }

    /// Inserts or replaces the value of `key`; returns the old value.
    pub fn insert(&self, key: K, value: V) -> Option<V> {
        let old = {
            let mut entries = self.inner.entries.try_borrow_mut().ok()?;
            entries.insert(key.clone(), value)
        };
        let new_key = old.is_none();
        self.inner.log.push(if new_key {
            MapPatch::Insert(key.clone())
        } else {
            MapPatch::Update(key.clone())
        });
        batch(|| {
            if new_key {
                self.inner.structure.notify();
            }
            self.inner.any.set(self.inner.log.revision.get());
            self.inner.nodes.notify(&key);
        });
        old
    }
    /// Removes `key`; returns its value.
    pub fn remove(&self, key: &K) -> Option<V> {
        let old = self.inner.entries.try_borrow_mut().ok()?.remove(key)?;
        self.inner.log.push(MapPatch::Remove(key.clone()));
        batch(|| {
            self.inner.structure.notify();
            self.inner.any.set(self.inner.log.revision.get());
            self.inner.nodes.notify(key);
        });
        self.inner.nodes.forget_if_idle(key);
        Some(old)
    }
    /// Changes the value of `key` in place. False when the key is absent or
    /// the map is being read or changed right now.
    pub fn update(&self, key: &K, f: impl FnOnce(&mut V)) -> bool {
        {
            let Ok(mut entries) = self.inner.entries.try_borrow_mut() else {
                return false;
            };
            let Some(value) = entries.get_mut(key) else {
                return false;
            };
            f(value);
        }
        self.inner.log.push(MapPatch::Update(key.clone()));
        batch(|| {
            self.inner.any.set(self.inner.log.revision.get());
            self.inner.nodes.notify(key);
        });
        true
    }
    /// Replaces every entry (a reset).
    pub fn set(&self, entries: HashMap<K, V>) {
        let old = {
            let Ok(mut current) = self.inner.entries.try_borrow_mut() else {
                return;
            };
            std::mem::replace(&mut *current, entries)
        };
        self.inner.log.push(MapPatch::Reset);
        batch(|| {
            self.inner.structure.notify();
            self.inner.any.set(self.inner.log.revision.get());
            self.inner.nodes.notify_all();
        });
        drop(old);
    }
    /// Removes every entry (a reset).
    pub fn clear(&self) {
        self.set(HashMap::new());
    }
}

impl<K: Eq + Hash + Clone + 'static, V: Clone + 'static> MapSignal<K, V> {
    /// Clone of the value of `key` (tracks only that key).
    pub fn get(&self, key: &K) -> Option<V> {
        self.with(key, V::clone)
    }
}

impl Signal<()> {
    /// Records a dependency of the current observer on this signal.
    pub(crate) fn track(&self) {
        self.track_any();
    }
}

impl<T> Signal<T> {
    /// Records a dependency of the current observer on this signal, without
    /// reading its value.
    pub(crate) fn track_any(&self) {
        let key = self.key;
        with_rt(|rt| rt.track(key));
    }
    /// How many computeds and effects read this signal now.
    pub(crate) fn observer_count(&self) -> usize {
        let key = self.key;
        with_rt(|rt| rt.node(key).map_or(0, |n| n.observers.len()))
    }
}
