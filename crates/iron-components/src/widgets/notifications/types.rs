//! Identifiers, aliases and constants of the toast and notifications.

use super::*;

/// Identifier of a shown notification (stable while it exists).
pub type NotificationId = u64;

/// Action callback; runs on the thread that performed the action (the UI one, for
/// clicks and keyboard).
pub type NotificationCallback = Arc<dyn Fn() + Send + Sync>;

pub(super) type ResultHook = Arc<dyn Fn(&ActiveNotification, NotificationResult) + Send + Sync>;
pub(super) type Waker = Arc<dyn Fn() + Send + Sync>;

/// Key that moves focus to the toast stack.
pub const TOAST_FOCUS_KEY: u32 = 117; // F6
/// Items visible by default.
pub const DEFAULT_MAX_VISIBLE: usize = 3;
/// Maximum width of a toast (dp).
pub const TOAST_MAX_WIDTH: f32 = 360.0;
/// Margin from the stack to the host edge (dp).
pub const TOAST_MARGIN: f32 = 16.0;
/// Space between stacked toasts (dp).
pub const TOAST_GAP: f32 = 8.0;

pub(super) const ICON: u32 = 20;
pub(super) const CLOSE_ICON: u32 = 24;
pub(super) const PAD: f32 = 16.0;
