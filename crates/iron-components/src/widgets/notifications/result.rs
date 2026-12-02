//! Result of a notification and the active notification.

use super::*;

/// How a notification left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationResult {
    /// The user used the action button.
    ActionPerformed,
    /// The user dismissed the notification.
    Dismissed,
    /// The deadline expired.
    TimedOut,
    /// Removed by [`NotificationController::clear`].
    Cleared,
}

/// Snapshot of a notification in the stack or the queue.
#[derive(Debug, Clone)]
pub struct ActiveNotification {
    /// Identifier of the notification in the stack.
    pub id: NotificationId,
    /// Notification data.
    pub notification: Notification,
    /// How many times it was shown (deduplication); 1 the first time.
    pub count: u32,
}
