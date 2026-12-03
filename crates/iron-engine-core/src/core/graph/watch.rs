//! Observing explicit sources (`watch`), effects that receive their
//! previous value, and `Selector`, which wakes only the keys that changed.

use super::{batch, untrack, Effect, Owner, Signal};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::{Rc, Weak};

/// Calls `callback(new, previous)` whenever what `sources` read changes.
/// Only `sources` is tracked: signals read inside `callback` are not
/// dependencies. The callback does not run on creation (see
/// [`watch_immediate`]). The returned effect belongs to the current owner;
/// [`Effect::dispose`] stops it earlier.
/// ```
/// use iron_engine_core::core::graph::{watch, Signal};
/// use std::{cell::RefCell, rc::Rc};
///
/// let page = Signal::new(1_u32);
/// let log = Rc::new(RefCell::new(Vec::new()));
/// let seen = log.clone();
/// let _w = watch(move || page.get(), move |now, before| {
///     seen.borrow_mut().push((*now, before.copied()));
/// });
/// page.set(2);
/// page.set(3);
/// assert_eq!(*log.borrow(), [(2, Some(1)), (3, Some(2))]);
/// ```
#[track_caller]
pub fn watch<T: 'static>(
    sources: impl Fn() -> T + 'static,
    callback: impl FnMut(&T, Option<&T>) + 'static,
) -> Effect {
    watch_inner(sources, callback, false)
}

/// Like [`watch`], and also calls `callback(current, None)` on creation.
#[track_caller]
pub fn watch_immediate<T: 'static>(
    sources: impl Fn() -> T + 'static,
    callback: impl FnMut(&T, Option<&T>) + 'static,
) -> Effect {
    watch_inner(sources, callback, true)
}

#[track_caller]
fn watch_inner<T: 'static>(
    sources: impl Fn() -> T + 'static,
    callback: impl FnMut(&T, Option<&T>) + 'static,
    immediate: bool,
) -> Effect {
    let state = RefCell::new((None::<T>, callback));
    Effect::new(move || {
        let current = sources();
        // A re-entrant run (the callback writing what `sources` reads) finds
        // the state busy: that nested change is seen by the outer run's
        // next pass instead.
        let Ok(mut state) = state.try_borrow_mut() else {
            return;
        };
        let (previous, callback) = &mut *state;
        if immediate || previous.is_some() {
            untrack(|| callback(&current, previous.as_ref()));
        }
        *previous = Some(current);
    })
}

impl Effect {
    /// An effect that receives the value its previous run returned
    /// (`None` on the first run), for diffing or accumulating across runs.
    /// ```
    /// use iron_engine_core::core::graph::{Effect, Signal};
    /// use std::{cell::Cell, rc::Rc};
    ///
    /// let count = Signal::new(1_i32);
    /// let delta = Rc::new(Cell::new(0));
    /// let d = delta.clone();
    /// let _e = Effect::new_with(move |previous: Option<i32>| {
    ///     let now = count.get();
    ///     d.set(now - previous.unwrap_or(now));
    ///     now
    /// });
    /// count.set(5);
    /// assert_eq!(delta.get(), 4);
    /// ```
    #[track_caller]
    pub fn new_with<T: 'static>(f: impl FnMut(Option<T>) -> T + 'static) -> Self {
        let state = RefCell::new((None::<T>, f));
        Effect::new(move || {
            let Ok(mut state) = state.try_borrow_mut() else {
                return;
            };
            let (previous, f) = &mut *state;
            let last = previous.take();
            *previous = Some(f(last));
        })
    }
}

/// "is this key the selected one?" for many keys, waking only the
/// keys whose answer changed. With a plain `selected == key` read, every
/// observer of the selection re-runs on each change; through a selector, a
/// change from `a` to `b` wakes the observers of `a` and `b` only.
///
/// Each key asked for gets one small node, kept until the selector is
/// dropped. Cloning shares the selector.
/// ```
/// use iron_engine_core::core::graph::{Selector, Signal};
///
/// let selected = Signal::new(Some(2_usize));
/// let selector = Selector::new(move || selected.get());
/// assert!(selector.is_selected(&Some(2)));
/// selected.set(Some(4));
/// assert!(!selector.is_selected(&Some(2)));
/// assert!(selector.is_selected(&Some(4)));
/// ```
pub struct Selector<K: 'static> {
    inner: Rc<SelectorInner<K>>,
}

impl<K: 'static> Clone for Selector<K> {
    fn clone(&self) -> Self {
        Self {
            inner: Rc::clone(&self.inner),
        }
    }
}

impl<K: 'static> std::fmt::Debug for Selector<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Selector")
            .field("keys", &self.inner.keys.borrow().len())
            .finish()
    }
}

struct SelectorInner<K: 'static> {
    /// Owns the watching effect and the per-key signals.
    owner: Owner,
    current: RefCell<Option<K>>,
    keys: RefCell<HashMap<K, Signal<bool>>>,
}

impl<K: Eq + Hash + Clone + 'static> Selector<K> {
    /// Follows `source` (tracked), usually a read of the selection signal.
    #[track_caller]
    pub fn new(source: impl Fn() -> K + 'static) -> Self {
        let inner = Rc::new(SelectorInner {
            owner: Owner::new(),
            current: RefCell::new(None),
            keys: RefCell::new(HashMap::new()),
        });
        let weak: Weak<SelectorInner<K>> = Rc::downgrade(&inner);
        inner.owner.run(|| {
            Effect::new(move || {
                let next = source();
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                untrack(|| inner.moved_to(next));
            });
        });
        Self { inner }
    }

    /// Whether `key` is the current value of the source. Tracked: the reader
    /// re-runs only when this key becomes or stops being the selected one.
    pub fn is_selected(&self, key: &K) -> bool {
        self.signal_for(key).get()
    }

    /// The boolean signal of `key` (created on first use), for a `Prop` or a
    /// `Bind` that should wake only when this key's answer changes.
    pub fn signal_for(&self, key: &K) -> Signal<bool> {
        if let Some(signal) = self.inner.keys.borrow().get(key) {
            return *signal;
        }
        let selected = self.inner.current.borrow().as_ref() == Some(key);
        let signal = Signal::new_in(&self.inner.owner, selected);
        self.inner.keys.borrow_mut().insert(key.clone(), signal);
        signal
    }

    /// The source's current value.
    pub fn selected(&self) -> Option<K> {
        self.inner.current.borrow().clone()
    }
}

impl<K: Eq + Hash + Clone + 'static> SelectorInner<K> {
    /// The source moved to `next`: the old key turns off and `next` on, in
    /// one batch.
    fn moved_to(&self, next: K) {
        let previous = self.current.replace(Some(next.clone()));
        if previous.as_ref() == Some(&next) {
            return;
        }
        let (old, new) = {
            let keys = self.keys.borrow();
            (
                previous.as_ref().and_then(|k| keys.get(k).copied()),
                keys.get(&next).copied(),
            )
        };
        batch(|| {
            if let Some(old) = old {
                old.set_if_changed(false);
            }
            if let Some(new) = new {
                new.set_if_changed(true);
            }
        });
    }
}
