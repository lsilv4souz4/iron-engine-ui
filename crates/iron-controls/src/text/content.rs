//! What a text shows: a plain string of its own, or a signal once something
//! outside the widget can write to it.
use iron_engine_core::core::{
    dirty::{Dirty, DirtyFlags},
    graph::{Owner, Signal},
    reactive::{DisposableSubscription, WidgetWakeBinding},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

type Wake = Arc<dyn Fn() + Send + Sync>;

/// The text of an [`Md3Text`](super::Md3Text). Most texts never change or are
/// changed through the widget: those are a string and nothing else. The
/// signal, its subscriptions and its owner come with the first call that
/// needs them.
#[derive(Debug)]
pub(super) struct Content {
    held: RefCell<Held>,
    wake: RefCell<Option<Waker>>,
    /// The text changed since the last `tick`.
    changed: Rc<Cell<bool>>,
}

#[derive(Debug)]
enum Held {
    Own(String),
    Shared(Box<Shared>),
}

#[derive(Debug)]
struct Shared {
    signal: Signal<String>,
    wake: WidgetWakeBinding,
    /// True while the widget itself writes: the host is ticking it already,
    /// and a wake would only cost a frame.
    quiet: Arc<AtomicBool>,
    _subscription: DisposableSubscription,
    /// Frees the signal made here. Last, so it goes after the subscription.
    _owner: Option<Owner>,
}

#[derive(Clone)]
struct Waker(Wake);

impl std::fmt::Debug for Waker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Waker")
    }
}

const CHANGED: Dirty = Dirty::LAYOUT.union(Dirty::TEXT).union(Dirty::PAINT);

impl Shared {
    fn new(
        signal: Signal<String>,
        owner: Option<Owner>,
        flags: &DirtyFlags,
        changed: &Rc<Cell<bool>>,
    ) -> Box<Self> {
        let (flags, changed) = (flags.clone(), changed.clone());
        let subscription = signal.subscribe_disposable(move || {
            changed.set(true);
            flags.mark(CHANGED);
        });
        Box::new(Self {
            signal,
            wake: Default::default(),
            quiet: Arc::new(AtomicBool::new(false)),
            _subscription: subscription,
            _owner: owner,
        })
    }

    fn bind_wake(&mut self, wake: &Waker) {
        let (quiet, wake) = (self.quiet.clone(), wake.0.clone());
        self.wake.bind(
            &self.signal,
            Arc::new(move || {
                if !quiet.load(Ordering::Relaxed) {
                    wake();
                }
            }),
        );
    }
}

impl Content {
    pub(super) fn own(text: String) -> Self {
        Self::holding(Held::Own(text), Default::default())
    }

    pub(super) fn shared(signal: Signal<String>, flags: &DirtyFlags) -> Self {
        let changed = Default::default();
        let held = Held::Shared(Shared::new(signal, None, flags, &changed));
        Self::holding(held, changed)
    }

    fn holding(held: Held, changed: Rc<Cell<bool>>) -> Self {
        Self {
            held: RefCell::new(held),
            wake: RefCell::new(None),
            changed,
        }
    }

    /// Reads the text in place.
    pub(super) fn with<R: Default>(&self, read: impl FnOnce(&String) -> R) -> R {
        let signal = match &*self.held.borrow() {
            Held::Own(text) => return read(text),
            Held::Shared(shared) => shared.signal,
        };
        signal.with(read)
    }

    /// The text as a signal, made now when it was only a string.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub(super) fn signal(&self, flags: &DirtyFlags) -> Signal<String> {
        let mut held = self.held.borrow_mut();
        let text = match &mut *held {
            Held::Shared(shared) => return shared.signal,
            Held::Own(text) => std::mem::take(text),
        };
        let owner = Owner::new();
        let signal = Signal::new_in(&owner, text);
        let mut shared = Shared::new(signal, Some(owner), flags, &self.changed);
        if let Some(wake) = &*self.wake.borrow() {
            shared.bind_wake(wake);
        }
        *held = Held::Shared(shared);
        signal
    }

    /// Writes the text and wakes the host; `false` when it was the same.
    pub(super) fn set(&self, text: String, flags: &DirtyFlags) -> bool {
        self.write(text, flags, false)
    }

    /// Writes the text from the widget's own `tick` or `layout`.
    pub(super) fn set_quiet(&self, text: String, flags: &DirtyFlags) -> bool {
        self.write(text, flags, true)
    }

    fn write(&self, mut text: String, flags: &DirtyFlags, silent: bool) -> bool {
        let shared = match &mut *self.held.borrow_mut() {
            Held::Shared(shared) => Some((shared.signal, shared.quiet.clone())),
            Held::Own(own) if *own == text => return false,
            Held::Own(own) => {
                std::mem::swap(own, &mut text);
                None
            }
        };
        // Nothing is borrowed from here on: what a write runs may read back.
        if let Some((signal, quiet)) = shared {
            quiet.store(silent, Ordering::Relaxed);
            let changed = signal.set_if_changed(text);
            quiet.store(false, Ordering::Relaxed);
            return changed;
        }
        self.changed.set(true);
        flags.mark(CHANGED);
        if !silent {
            let wake = self.wake.borrow().clone();
            if let Some(Waker(wake)) = wake {
                wake();
            }
        }
        true
    }

    pub(super) fn set_wake(&mut self, wake: Wake) {
        let wake = Waker(wake);
        if let Held::Shared(shared) = self.held.get_mut() {
            shared.bind_wake(&wake);
        }
        *self.wake.get_mut() = Some(wake);
    }

    /// Whether the text changed since the last call.
    pub(super) fn take_changed(&self) -> bool {
        self.changed.take()
    }
}

#[cfg(test)]
mod tests {
    use super::super::Md3Text;
    use super::*;
    use iron_engine_core::core::graph;
    use iron_engine_core::core::widget::Widget;
    use std::sync::atomic::AtomicUsize;

    fn counted(text: &mut Md3Text) -> Arc<AtomicUsize> {
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = wakes.clone();
        text.set_wakeup_notifier(Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        }));
        wakes
    }

    #[test]
    fn a_fixed_text_makes_no_signal_until_one_is_asked_for() {
        let before = graph::live_node_count();
        let mut text = Md3Text::new("a");
        let wakes = counted(&mut text);
        text.tick(0.0);
        text.set_text("b");
        assert_eq!(graph::live_node_count(), before);
        assert!(text.tick(0.0), "a write is seen by the next tick");
        assert!(!text.tick(0.0));
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        text.set_text("b");
        assert_eq!(wakes.load(Ordering::Relaxed), 1, "the same text is no news");

        let signal = text.signal();
        assert_eq!(graph::live_node_count(), before + 1);
        assert_eq!(signal.get(), "b");
        text.set_text("c");
        assert_eq!(signal.get(), "c");
        signal.set("d".to_owned());
        assert_eq!((text.text(), text.tick(0.0)), ("d".to_owned(), true));
        assert_eq!(wakes.load(Ordering::Relaxed), 3);
        assert_eq!(text.signal().id(), signal.id());
        drop(text);
        assert_eq!(graph::live_node_count(), before, "freed with the text");
    }
}
