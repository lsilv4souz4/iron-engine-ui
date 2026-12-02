//! Notice of pending child replies (`ReplyNotify`).

use super::*;

/// Waker of the pending child replies: marks that an answer arrived and
/// wakes the host, so `tick` only polls when something resolved (no frame
/// is spent waiting).
#[derive(Default)]
pub(crate) struct ReplyNotify {
    pub(super) ready: AtomicBool,
    wake: Mutex<Option<HostWake>>,
}

impl ReplyNotify {
    pub(crate) fn set_host(&self, wake: HostWake) {
        if let Ok(mut slot) = self.wake.lock() {
            *slot = Some(wake);
        }
    }
    /// Takes the "an answer arrived" mark.
    pub(crate) fn take(&self) -> bool {
        self.ready.swap(false, Ordering::AcqRel)
    }
}

impl Wake for ReplyNotify {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.ready.store(true, Ordering::Release);
        let host = self.wake.lock().ok().and_then(|w| w.clone());
        if let Some(host) = host {
            host();
        }
    }
}
