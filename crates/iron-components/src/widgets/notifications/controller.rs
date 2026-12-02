//! Notification controller: structure, defaults and deadline arming.

use super::*;

/// Shared notification queue (`Clone + Send + Sync`).
#[derive(Clone)]
pub struct NotificationController {
    pub(super) inner: Arc<Mutex<State>>,
}

impl std::fmt::Debug for NotificationController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = self.lock();
        f.debug_struct("NotificationController")
            .field("visible", &s.visible.len())
            .field("queued", &s.queue.len())
            .field("max_visible", &s.max_visible)
            .field("position", &s.position)
            .field("paused", &s.paused)
            .finish_non_exhaustive()
    }
}

impl Default for NotificationController {
    fn default() -> Self {
        Self::new()
    }
}

pub(super) fn now_for(handle: Option<&MainHandle>) -> Duration {
    match handle {
        Some(h) => h.now(),
        None => Clock::current().now(),
    }
}

/// Arms the deadline of `e` (visible, not paused) from the remaining time.
pub(super) fn arm(
    e: &mut Entry,
    handle: Option<&MainHandle>,
    now: Duration,
    weak: &Weak<Mutex<State>>,
    _key: u64,
) {
    e.polling = false;
    e.timer = None;
    let Some(remaining) = e.remaining else {
        e.deadline = None;
        return;
    };
    e.deadline = Some(now + remaining);
    e.epoch += 1;
    let (id, epoch, weak) = (e.id, e.epoch, weak.clone());
    let timer = handle.and_then(|h| {
        h.run_after(remaining, move |_| {
            if let Some(inner) = weak.upgrade() {
                NotificationController { inner }.expire(id, epoch);
            }
        })
        .ok()
    });
    e.polling = timer.is_none();
    e.timer = timer;
}
