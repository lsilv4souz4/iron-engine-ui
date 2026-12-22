//! Properties that can be a value, a signal or a derived value.
//!
//! A [`Prop<T>`] is what a widget builder accepts for a visual property
//! (label, enabled, selected, value, visible, progress). It is cheap to build
//! from whatever the application has:
//!
//! ```
//! use iron_engine_core::core::graph::{Computed, Signal};
//! use iron_engine_core::core::prop::Prop;
//!
//! let fixed: Prop<String> = "Save".into();
//! let count = Signal::new(0_i32);
//! let live: Prop<String> = Prop::derived(move || format!("{} itens", count.get()));
//! let flag: Prop<bool> = Computed::new(move || count.get() > 3).into();
//! assert_eq!(fixed.get(), "Save");
//! count.set(5);
//! assert_eq!(live.get(), "5 itens");
//! assert!(flag.get());
//! ```
//!
//! `Prop::get` records the dependency automatically when it runs inside a
//! computed or effect. Widgets do not read props in a tracked scope on every
//! frame; they own a [`Bind`] (one per dynamic property) that holds the
//! tracking [`Scope`]: when the source changes the
//! bind keeps the new value, wakes the host and the widget applies it on its
//! next `tick`/`layout`. Dropping the widget drops the bind, which disposes
//! the effect. Fixed props cost nothing: no node, no bind.

use crate::core::graph::{self, Computed, Effect, Scope, Signal};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

/// Host wake-up callback (see `Widget::set_wakeup_notifier`).
pub type HostWake = Arc<dyn Fn() + Send + Sync>;

/// A property: fixed value, signal, computed or a
/// closure over signals.
pub enum Prop<T> {
    /// Constant. No graph node.
    Fixed(T),
    /// Writable graph state.
    Signal(Signal<T>),
    /// Derived, cached value.
    Computed(Computed<T>),
    /// Closure evaluated on every read; the signals it reads are tracked by
    /// whoever reads the prop. No node, no cache.
    Derived(Rc<dyn Fn() -> T>),
}

impl<T: Clone> Clone for Prop<T> {
    fn clone(&self) -> Self {
        match self {
            Self::Fixed(v) => Self::Fixed(v.clone()),
            Self::Signal(s) => Self::Signal(*s),
            Self::Computed(c) => Self::Computed(*c),
            Self::Derived(f) => Self::Derived(f.clone()),
        }
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Prop<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fixed(v) => f.debug_tuple("Prop::Fixed").field(v).finish(),
            Self::Signal(s) => f.debug_tuple("Prop::Signal").field(s).finish(),
            Self::Computed(c) => f.debug_tuple("Prop::Computed").field(c).finish(),
            Self::Derived(_) => f.write_str("Prop::Derived(..)"),
        }
    }
}

impl<T: Default> Default for Prop<T> {
    fn default() -> Self {
        Self::Fixed(T::default())
    }
}

impl<T> From<T> for Prop<T> {
    fn from(value: T) -> Self {
        Self::Fixed(value)
    }
}
impl From<&str> for Prop<String> {
    fn from(value: &str) -> Self {
        Self::Fixed(value.to_owned())
    }
}
impl From<&String> for Prop<String> {
    fn from(value: &String) -> Self {
        Self::Fixed(value.clone())
    }
}
impl<T> From<Signal<T>> for Prop<T> {
    fn from(value: Signal<T>) -> Self {
        Self::Signal(value)
    }
}
impl<T> From<Computed<T>> for Prop<T> {
    fn from(value: Computed<T>) -> Self {
        Self::Computed(value)
    }
}
impl<T> From<&Signal<T>> for Prop<T> {
    fn from(value: &Signal<T>) -> Self {
        Self::Signal(*value)
    }
}

impl<T: 'static> Prop<T> {
    /// Marks the signal behind the prop as holding a secret
    /// ([`Signal::mark_secret`]); other kinds of prop hold no state to
    /// capture.
    pub fn mark_secret(&self) {
        if let Self::Signal(signal) = self {
            signal.mark_secret();
        }
    }
}

impl<T> Prop<T> {
    /// A prop computed by `f` on every read; reads inside `f` are tracked.
    pub fn derived(f: impl Fn() -> T + 'static) -> Self {
        Self::Derived(Rc::new(f))
    }
    /// True when the value can change by itself (everything but `Fixed`).
    pub fn is_dynamic(&self) -> bool {
        !matches!(self, Self::Fixed(_))
    }
    /// True when [`try_set`](Self::try_set) can store a value.
    pub fn is_writable(&self) -> bool {
        matches!(self, Self::Signal(_))
    }
}

impl Prop<bool> {
    /// The opposite flag (`enabled` from `disabled` and back). A fixed value
    /// stays fixed; any other source becomes a derived read-only prop.
    pub fn negate(self) -> Self {
        match self {
            Self::Fixed(v) => Self::Fixed(!v),
            other => Self::derived(move || !other.get()),
        }
    }
}

impl<T: Clone + PartialEq + 'static> Prop<T> {
    /// Current value, recording the dependency when read inside a computed or
    /// effect. `None` only if the source was disposed with its scope.
    pub fn try_get(&self) -> Option<T> {
        match self {
            Self::Fixed(v) => Some(v.clone()),
            Self::Signal(s) => s.try_get(),
            Self::Computed(c) => c.try_get(),
            Self::Derived(f) => Some(f()),
        }
    }
    /// Like [`try_get`](Self::try_get) with `T::default()` for a disposed source.
    pub fn get(&self) -> T
    where
        T: Default,
    {
        self.try_get().unwrap_or_default()
    }
    /// The same source as an `Option` prop (`Some` while alive), e.g. an `f32`
    /// signal as an optional progress where `None` means indeterminate.
    pub fn some(self) -> Prop<Option<T>> {
        match self {
            Self::Fixed(v) => Prop::Fixed(Some(v)),
            other => Prop::derived(move || other.try_get()),
        }
    }
    /// Whether the source still exists: `false` for a signal or a computed
    /// disposed with its owner, which will never change again. A fixed value
    /// is always alive, and so is a closure, whose reads are not known here.
    pub fn is_alive(&self) -> bool {
        match self {
            Self::Fixed(_) | Self::Derived(_) => true,
            Self::Signal(s) => s.is_alive(),
            Self::Computed(c) => c.is_alive(),
        }
    }
    /// Current value without recording a dependency.
    pub fn get_untracked(&self) -> Option<T> {
        graph::untrack(|| self.try_get())
    }
    /// Writes through to a writable source. Returns `false` for fixed,
    /// computed and derived props, which have nothing to write to.
    pub fn try_set(&self, value: T) -> bool {
        match self {
            Self::Signal(s) => {
                // Equal writes are silent: a two-way bind never echoes.
                s.set_if_changed(value);
                s.is_alive()
            }
            _ => false,
        }
    }
}

struct BindShared<T> {
    last: RefCell<Option<T>>,
    pending: RefCell<Option<T>>,
    wake: RefCell<Option<HostWake>>,
    live: Cell<bool>,
    /// The widget node marked dirty when the value really changes.
    mark: RefCell<Option<(crate::core::dirty::DirtyFlags, crate::core::dirty::Dirty)>>,
}

impl<T> BindShared<T> {
    fn mark_dirty(&self) {
        if let Some((flags, kinds)) = self.mark.borrow().as_ref() {
            flags.mark(*kinds);
        }
    }
    fn wake(&self) {
        let wake = self.wake.borrow().clone();
        if let Some(wake) = wake {
            wake();
        }
    }
}

/// The reactive owner of one dynamic widget property.
///
/// It runs one effect inside its own [`Scope`]: when the prop's source changes
/// the effect keeps the new value, and wakes the host (only the window of the
/// widget that owns the bind). The widget applies the value with
/// [`apply`](Self::apply) or [`take`](Self::take) from `tick`/`layout`.
/// Equal values never wake anything. Dropping the bind disposes the effect.
pub struct Bind<T> {
    prop: Prop<T>,
    shared: Rc<BindShared<T>>,
    scope: Scope,
    guard: Option<Box<dyn std::any::Any>>,
}

impl<T: Clone + PartialEq + 'static> Bind<T> {
    /// Starts tracking `prop`. The current value is considered already applied
    /// by the widget; only later changes become pending.
    ///
    /// With the `inspector` feature its effect is recorded at the caller's
    /// line: through a widget constructor, the line of the app that built the
    /// widget, the same one [`WidgetId::origin`](crate::core::WidgetId::origin)
    /// gives.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(prop: Prop<T>) -> Self {
        let at = std::panic::Location::caller();
        let shared = Rc::new(BindShared {
            last: RefCell::new(None),
            pending: RefCell::new(None),
            wake: RefCell::new(None),
            live: Cell::new(false),
            mark: RefCell::new(None),
        });
        let scope = Scope::new();
        scope.run(|| {
            let shared = shared.clone();
            let source = prop.clone();
            Effect::new_at(at, move || {
                let Some(value) = source.try_get() else {
                    return;
                };
                if shared.last.borrow().as_ref() == Some(&value) {
                    return;
                }
                *shared.last.borrow_mut() = Some(value.clone());
                if shared.live.get() {
                    *shared.pending.borrow_mut() = Some(value);
                    shared.mark_dirty();
                    shared.wake();
                }
            });
        });
        shared.live.set(true);
        Self {
            prop,
            shared,
            scope,
            guard: None,
        }
    }
    /// When the source really changes, also mark `kinds` on `flags` (the
    /// widget node that owns this bind), so only that node is re-laid out or
    /// repainted instead of the whole window.
    pub fn marking(
        self,
        flags: crate::core::dirty::DirtyFlags,
        kinds: crate::core::dirty::Dirty,
    ) -> Self {
        *self.shared.mark.borrow_mut() = Some((flags, kinds));
        self
    }
    /// Keeps `guard` alive for as long as this bind lives (a subscriber
    /// counter, a lease). Replaces a previous guard.
    pub fn with_guard(mut self, guard: impl std::any::Any) -> Self {
        self.guard = Some(Box::new(guard));
        self
    }
    /// Value changed since the last call, if any.
    pub fn take(&self) -> Option<T> {
        self.shared.pending.borrow_mut().take()
    }
    /// Stores a pending change in `target`; true when `target` changed.
    pub fn apply(&self, target: &mut T) -> bool {
        match self.take() {
            Some(value) if *target != value => {
                *target = value;
                true
            }
            _ => false,
        }
    }
    /// [`apply`](Self::apply) for an optional bind (a fixed prop has none).
    pub fn sync(bind: Option<&Self>, target: &mut T) -> bool {
        bind.is_some_and(|bind| bind.apply(target))
    }
    /// [`set_wake`](Self::set_wake) for an optional bind.
    pub fn wake(bind: Option<&Self>, wake: &HostWake) {
        if let Some(bind) = bind {
            bind.set_wake(wake.clone());
        }
    }
    /// True when a change is waiting to be applied.
    pub fn has_pending(&self) -> bool {
        self.shared.pending.borrow().is_some()
    }
    /// Sets the host wake called when the source changes.
    pub fn set_wake(&self, wake: HostWake) {
        *self.shared.wake.borrow_mut() = Some(wake);
    }
    /// Two-way: stores `value` in the source signal
    /// without echoing it back as a pending change. False when read-only.
    pub fn write(&self, value: T) -> bool {
        if !self.prop.is_writable() {
            return false;
        }
        *self.shared.last.borrow_mut() = Some(value.clone());
        self.shared.pending.borrow_mut().take();
        self.prop.try_set(value)
    }
    /// True when the source accepts [`write`](Self::write).
    pub fn is_writable(&self) -> bool {
        self.prop.is_writable()
    }
    /// The tracked source.
    pub fn prop(&self) -> &Prop<T> {
        &self.prop
    }
    /// Whether the tracked source still exists ([`Prop::is_alive`]). A bind
    /// whose source is gone reports no further change: a state that waits
    /// for one (busy until the source says otherwise) has to end here.
    pub fn source_alive(&self) -> bool {
        self.prop.is_alive()
    }
    /// Nodes owned by this bind (0 after the source is gone).
    pub fn node_count(&self) -> usize {
        self.scope.len()
    }
}

impl<T: Clone + PartialEq + 'static> Clone for Bind<T> {
    /// A clone tracks the same source with its own scope and pending slot.
    fn clone(&self) -> Self {
        let clone = Self::new(self.prop.clone());
        *clone.shared.mark.borrow_mut() = self.shared.mark.borrow().clone();
        if let Some(wake) = self.shared.wake.borrow().clone() {
            clone.set_wake(wake);
        }
        clone
    }
}

impl<T> std::fmt::Debug for Bind<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bind")
            .field("pending", &self.shared.pending.borrow().is_some())
            .finish_non_exhaustive()
    }
}

impl<T> PartialEq for Bind<T> {
    /// A bind is reactive plumbing, not widget state: two widgets with equal
    /// fields compare equal whatever they are bound to.
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<T: Clone + PartialEq + Default + 'static> Prop<T> {
    /// Splits into the value to start with and, for a dynamic prop, the
    /// [`Bind`] that reports later changes. Builders use this:
    ///
    /// ```text
    /// let (label, bind) = label.into().into_parts();
    /// ```
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn into_parts(self) -> (T, Option<Bind<T>>) {
        match self {
            Self::Fixed(v) => (v, None),
            dynamic => {
                let initial = dynamic.get_untracked().unwrap_or_default();
                (initial, Some(Bind::new(dynamic)))
            }
        }
    }
}

struct WatchShared {
    pending: Cell<bool>,
    wake: RefCell<Option<HostWake>>,
    live: Cell<bool>,
    /// The widget node marked when something read changes (see
    /// [`Watch::marking`]).
    mark: RefCell<Option<(crate::core::dirty::DirtyFlags, crate::core::dirty::Dirty)>>,
}

/// Like [`Bind`] without a value: re-runs a closure of reads and reports
/// "something it read changed". For structural inputs such as the key of a
/// `DynamicView` or the inputs of a `StateObserver`, where the widget
/// recomputes the real value itself.
pub struct Watch {
    reads: Rc<dyn Fn()>,
    shared: Rc<WatchShared>,
    scope: Scope,
    effect: Effect,
}

impl Watch {
    /// `reads` is run once now and again whenever a signal it read changes.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(reads: impl Fn() + 'static) -> Self {
        Self::from_rc(Rc::new(reads))
    }
    #[cfg_attr(feature = "inspector", track_caller)]
    fn from_rc(reads: Rc<dyn Fn()>) -> Self {
        let at = std::panic::Location::caller();
        let shared = Rc::new(WatchShared {
            pending: Cell::new(false),
            wake: RefCell::new(None),
            live: Cell::new(false),
            mark: RefCell::new(None),
        });
        let scope = Scope::new();
        let effect = scope.run(|| {
            let shared = shared.clone();
            let reads = reads.clone();
            Effect::new_at(at, move || {
                reads();
                if shared.live.get() {
                    shared.pending.set(true);
                    if let Some((flags, kinds)) = shared.mark.borrow().as_ref() {
                        flags.mark(*kinds);
                    }
                    let wake = shared.wake.borrow().clone();
                    if let Some(wake) = wake {
                        wake();
                    }
                }
            })
        });
        shared.live.set(true);
        Self {
            reads,
            shared,
            scope,
            effect,
        }
    }
    /// When something the closure read changes, also mark `kinds` on
    /// `flags` (the widget node that owns this watch), like
    /// [`Bind::marking`]. Without it a retained container above, which
    /// remembers a clean or idle subtree until something is marked, would
    /// never ask the owner again. A clone of the watch does not mark.
    pub fn marking(
        self,
        flags: crate::core::dirty::DirtyFlags,
        kinds: crate::core::dirty::Dirty,
    ) -> Self {
        *self.shared.mark.borrow_mut() = Some((flags, kinds));
        self
    }
    /// True once per change of what the closure read.
    pub fn take(&self) -> bool {
        self.shared.pending.replace(false)
    }
    /// A change waits for [`take`](Self::take), which this does not consume
    /// (a widget whose layout takes it is not clean meanwhile).
    pub fn is_pending(&self) -> bool {
        self.shared.pending.get()
    }
    /// The closure read at least one signal on its last run, so a
    /// change of what it read is reported ([`take`](Self::take)) and marked
    /// ([`marking`](Self::marking)). A closure that reads only plain state
    /// (a `Cell`, a `RefCell`) is never told of a change: its owner has to
    /// read it again on every pass.
    pub fn reads_signals(&self) -> bool {
        self.effect.source_count() > 0
    }
    /// Sets the host wake called when a dependency changes.
    pub fn set_wake(&self, wake: HostWake) {
        *self.shared.wake.borrow_mut() = Some(wake);
    }
    /// Nodes owned by this watch.
    pub fn node_count(&self) -> usize {
        self.scope.len()
    }
}

impl Clone for Watch {
    fn clone(&self) -> Self {
        let clone = Self::from_rc(self.reads.clone());
        if let Some(wake) = self.shared.wake.borrow().clone() {
            clone.set_wake(wake);
        }
        clone
    }
}

impl std::fmt::Debug for Watch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watch")
            .field("pending", &self.shared.pending.get())
            .finish_non_exhaustive()
    }
}

impl PartialEq for Watch {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn counting_wake() -> (HostWake, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        (
            Arc::new(move || {
                c.fetch_add(1, Ordering::SeqCst);
            }),
            count,
        )
    }

    #[test]
    fn conversions_cover_value_signal_computed_legacy_and_closure() {
        let s = Signal::new(2_i32);
        let c = Computed::new(move || s.get() * 2);
        let legacy = Signal::new(7_i32);
        assert_eq!(Prop::from(1).get(), 1);
        assert_eq!(Prop::<i32>::from(s).get(), 2);
        assert_eq!(Prop::<i32>::from(c).get(), 4);
        assert_eq!(Prop::<i32>::from(&legacy).get(), 7);
        assert_eq!(Prop::derived(move || s.get() + 1).get(), 3);
        assert_eq!(Prop::<String>::from("a").get(), "a");
        assert!(!Prop::from(1).is_dynamic());
        assert!(Prop::<i32>::from(s).is_dynamic());
    }

    #[test]
    fn get_tracks_inside_a_computed_and_an_effect() {
        let s = Signal::new(1_i32);
        let legacy = Signal::new(10_i32);
        let a: Prop<i32> = s.into();
        let b: Prop<i32> = legacy.into();
        let sum = Computed::new(move || a.get() + b.get());
        assert_eq!(sum.try_get(), Some(11));
        s.set(2);
        assert_eq!(sum.try_get(), Some(12));
        legacy.set(20);
        assert_eq!(sum.try_get(), Some(22), "legacy reads are tracked too");
    }

    #[test]
    fn bind_wakes_once_per_real_change_and_only_its_owner() {
        let s = Signal::new(String::from("a"));
        let other = Signal::new(0_i32);
        let (wake, count) = counting_wake();
        let (other_wake, other_count) = counting_wake();
        let bind = Bind::new(Prop::Signal(s));
        let unrelated = Bind::new(Prop::Signal(other));
        bind.set_wake(wake);
        unrelated.set_wake(other_wake);
        s.set("a".into());
        assert_eq!(count.load(Ordering::SeqCst), 0, "equal write is silent");
        s.set("b".into());
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert_eq!(other_count.load(Ordering::SeqCst), 0, "unrelated bind");
        let mut shown = String::from("a");
        assert!(bind.apply(&mut shown));
        assert_eq!(shown, "b");
        assert!(!bind.apply(&mut shown), "nothing pending any more");
    }

    #[test]
    fn dropping_a_bind_disposes_its_effect() {
        let before = graph::live_node_count();
        let s = Signal::new(1_i32);
        let (wake, count) = counting_wake();
        {
            let bind = Bind::new(Prop::Signal(s));
            bind.set_wake(wake);
            assert_eq!(bind.node_count(), 1);
            assert_eq!(graph::live_node_count(), before + 2);
        }
        assert_eq!(graph::live_node_count(), before + 1);
        s.set(2);
        assert_eq!(count.load(Ordering::SeqCst), 0, "no wake after drop");
    }

    #[test]
    fn write_through_does_not_echo_as_pending() {
        let s = Signal::new(false);
        let bind = Bind::new(Prop::Signal(s));
        assert!(bind.write(true));
        assert_eq!(s.try_get(), Some(true));
        assert!(!bind.has_pending());
        let read_only = Bind::new(Prop::Computed(Computed::new(|| 1_i32)));
        assert!(!read_only.write(2));
    }

    #[test]
    fn watch_reports_changes_of_what_the_closure_read() {
        let key = Signal::new(1_i32);
        let (wake, count) = counting_wake();
        let watch = Watch::new(move || {
            let _ = key.get();
        });
        watch.set_wake(wake);
        assert!(!watch.take());
        key.set(2);
        assert!(watch.take());
        assert!(!watch.take());
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_bind_tells_when_its_source_is_gone() {
        let owner = graph::Owner::new();
        let s = Signal::new_in(&owner, true);
        let c = owner.run(|| Computed::new(move || s.get()));
        let (of_signal, of_computed) = (Bind::new(Prop::Signal(s)), Bind::new(Prop::Computed(c)));
        assert!(of_signal.source_alive() && of_computed.source_alive());
        assert!(Prop::from(1).is_alive());
        assert!(Prop::derived(|| 1).is_alive());
        drop(owner);
        assert!(!of_signal.source_alive() && !of_computed.source_alive());
        assert!(of_signal.take().is_none());
    }

    #[test]
    fn into_parts_gives_no_bind_for_fixed_values() {
        let (v, bind) = Prop::from(String::from("x")).into_parts();
        assert_eq!(v, "x");
        assert!(bind.is_none());
        let s = Signal::new(3_i32);
        let (v, bind) = Prop::Signal(s).into_parts();
        assert_eq!(v, 3);
        assert!(bind.is_some());
    }
}
