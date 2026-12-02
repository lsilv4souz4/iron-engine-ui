//! Internal state of the notification queue.

use super::*;

pub(super) struct Entry {
    pub(super) id: NotificationId,
    pub(super) notification: Notification,
    pub(super) count: u32,
    /// Remaining time of the deadline while it is not armed (queued or paused).
    pub(super) remaining: Option<Duration>,
    /// Absolute deadline on the clock when armed.
    pub(super) deadline: Option<Duration>,
    pub(super) shown_at: Duration,
    pub(super) epoch: u64,
    pub(super) timer: Option<TaskHandle>,
    /// No host: the widget checks the clock on `tick`.
    pub(super) polling: bool,
}

impl Entry {
    pub(super) fn snapshot(&self) -> ActiveNotification {
        ActiveNotification {
            id: self.id,
            notification: self.notification.clone(),
            count: self.count,
        }
    }
}

pub(super) struct State {
    pub(super) key: u64,
    pub(super) visible: Vec<Entry>,
    pub(super) queue: VecDeque<Entry>,
    pub(super) max_visible: usize,
    pub(super) position: ToastPosition,
    pub(super) paused: bool,
    pub(super) revision: u64,
    pub(super) next_id: NotificationId,
    pub(super) wakers: Vec<(u64, Waker)>,
    pub(super) handle: Option<MainHandle>,
    pub(super) on_result: Option<ResultHook>,
}

#[derive(Default)]
pub(super) struct Outcome {
    pub(super) finished: Vec<(ActiveNotification, NotificationResult)>,
    pub(super) changed: bool,
    pub(super) cancelled: Vec<TaskHandle>,
}
