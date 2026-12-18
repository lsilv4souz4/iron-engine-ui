//! Local listeners (UI thread) and the removal guard.

use super::*;

/// Local (UI thread) listener of a controller: `Some` when a
/// notification leaves, `None` when the state changes. Used by the snackbar
/// facade, whose callbacks are not `Send`.
pub(crate) type LocalListener = Rc<dyn Fn(Option<(&ActiveNotification, NotificationResult)>)>;

iron_thread_store::thread_store! {
    pub(super) static LOCAL: RefCell<HashMap<u64, Vec<(u64, LocalListener)>>> = RefCell::new(HashMap::new());
}

pub(super) static NEXT_KEY: AtomicU64 = AtomicU64::new(1);

pub(super) fn next_key() -> u64 {
    NEXT_KEY.fetch_add(1, Ordering::Relaxed)
}

/// Removes the local listener when dropped.
pub(crate) struct LocalListenerGuard {
    pub(super) key: u64,
    pub(super) token: u64,
}

impl Drop for LocalListenerGuard {
    fn drop(&mut self) {
        let (key, token) = (self.key, self.token);
        let _ = LOCAL.try_with(|map| {
            if let Ok(mut map) = map.try_borrow_mut() {
                if let Some(list) = map.get_mut(&key) {
                    list.retain(|(t, _)| *t != token);
                    if list.is_empty() {
                        map.remove(&key);
                    }
                }
            }
        });
    }
}
