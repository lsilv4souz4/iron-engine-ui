//! Parts and view of a toast (`ToastView`).

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Action,
    Close,
}

pub(super) struct ToastView {
    pub(super) data: ActiveNotification,
    pub(super) toast_id: WidgetId,
    pub(super) action_id: WidgetId,
    pub(super) close_id: WidgetId,
    /// 0 outside, 1 inside (opacity and slide).
    pub(super) enter: ExpressiveSpring,
    /// Distance from the anchoring edge (dp).
    pub(super) offset: ExpressiveSpring,
    pub(super) leaving: bool,
    pub(super) announced_count: u32,
    /// The message wrapped for a text width (`(width bits, lines)`),
    /// shared by the height, the paint and the hit boxes. Dropped when the
    /// notification or the metrics change.
    pub(super) lines_memo: std::cell::RefCell<Option<(u32, std::rc::Rc<[String]>)>>,
}
