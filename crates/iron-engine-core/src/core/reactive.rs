//! Widget-side helpers of the reactive system.
//!
//! The state primitive is [`graph::Signal`] (also exported as
//! `iron_engine_core::core::Signal`). The engine removed the old `Rc`-based
//! `reactive::Signal`, `create_signal`, `ReadSignal`, `WriteSignal` and
//! `WeakSignal`.

use crate::core::graph::{self, Signal};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

pub use graph::DisposableSubscription;

type HostWake = Arc<dyn Fn() + Send + Sync>;

/// Rebindable host notifier with an owned subscription. Unmounting the widget
/// removes its callback, even when a shared controller remains alive elsewhere.
#[derive(Default)]
pub struct WidgetWakeBinding {
    source: Option<u64>,
    wake: Rc<RefCell<Option<HostWake>>>,
    subscription: Option<DisposableSubscription>,
}
impl std::fmt::Debug for WidgetWakeBinding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WidgetWakeBinding")
            .field("bound", &self.subscription.is_some())
            .finish()
    }
}
impl WidgetWakeBinding {
    /// Binds the widget to `signal`: `wake` runs whenever the signal changes.
    pub fn bind<T: 'static>(&mut self, signal: &Signal<T>, wake: Arc<dyn Fn() + Send + Sync>) {
        *self.wake.borrow_mut() = Some(wake);
        let source = signal.id();
        if self.source == Some(source) && self.subscription.is_some() {
            return;
        }
        self.subscription = None;
        self.source = Some(source);
        let wake = self.wake.clone();
        self.subscription = Some(signal.subscribe_disposable(move || {
            let callback = wake.borrow().clone();
            if let Some(wake) = callback {
                wake();
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn wake_binding_follows_the_signal_and_unbinds_on_drop() {
        let signal = Signal::new(0_u8);
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let mut binding = WidgetWakeBinding::default();
        binding.bind(
            &signal,
            Arc::new(move || {
                c.fetch_add(1, Ordering::SeqCst);
            }),
        );
        binding.bind(&signal, Arc::new(|| {}));
        assert_eq!(signal.listener_count(), 1, "rebinding keeps one listener");
        signal.set(1);
        drop(binding);
        assert_eq!(signal.listener_count(), 0);
        signal.set(2);
        assert_eq!(
            count.load(Ordering::SeqCst),
            0,
            "latest wake replaced the first"
        );
    }
}
