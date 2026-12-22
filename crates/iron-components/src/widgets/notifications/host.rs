//! Structure of `Md3ToastHost` and the announcement text.

use super::*;

/// Overlay that stacks the toasts of a [`NotificationController`] over
/// the content. Place it at the root (it takes up the content area).
pub struct Md3ToastHost {
    /// The widest a toast gets; `None` follows the theme.
    pub(super) max_width: Option<iron_engine_core::css::MaxWidth>,
    /// The motion policy last taken from the layout engine.
    pub(super) motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    pub(super) id: WidgetId,
    pub(super) controller: NotificationController,
    pub(super) content: Vec<Box<dyn Widget>>,
    pub(super) metrics: UiMetrics,
    pub(super) views: Vec<ToastView>,
    pub(super) seen_revision: u64,
    pub(super) wake_slot: Arc<Mutex<Option<Waker>>>,
    pub(super) waker_token: u64,
    pub(super) registered: bool,
    pub(super) hovered: Option<(NotificationId, Option<Part>)>,
    pub(super) pressed: Option<(NotificationId, Part)>,
    pub(super) focused: Option<NotificationId>,
    pub(super) reduced: bool,
    /// Motion of the theme, for the springs of the toasts.
    pub(super) motion: md3_design::MotionTokens,
    pub(super) last_rect: Cell<LayoutRect>,
    pub(super) strings: &'static UiStrings,
    /// Text direction of the last layout (`*Start`/`*End` positions
    /// follow it: the start is the right edge in RTL).
    pub(super) rtl: bool,
    /// Retained layout of the content (the toasts are an overlay, not layout).
    pub(super) retained: iron_engine_core::core::dirty::RetainedContainer,
    /// Per-instance changes over the theme's `Toast` slot, for every toast
    /// of this host.
    pub(super) style: StyleOverride,
    /// State style of the toast under the pointer or with the focus.
    pub(super) toast_fade: ItemFade<NotificationId>,
    /// State style of the action and of the close button of a toast (the
    /// `ToolbarItem` slot).
    pub(super) parts_fade: ItemFade<(NotificationId, Part)>,
}

impl std::fmt::Debug for Md3ToastHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3ToastHost")
            .field("id", &self.id)
            .field("toasts", &self.views.len())
            .finish_non_exhaustive()
    }
}

impl Drop for Md3ToastHost {
    fn drop(&mut self) {
        self.controller.remove_waker(self.waker_token);
    }
}

pub(super) fn announcement(a: &ActiveNotification) -> String {
    let n = &a.notification;
    let mut text = match &n.title {
        Some(t) => format!("{t}. {}", n.message),
        None => n.message.clone(),
    };
    if a.count > 1 {
        text.push_str(&format!(" (×{})", a.count));
    }
    text
}
