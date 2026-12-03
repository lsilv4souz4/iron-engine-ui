//! Overlay of the cascading menus: click boxes of open popups.

use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::widget::WidgetId;
use iron_engine_core::layout::engine::LayoutRect;

/// Click boxes of an open popup: the light-dismiss layer (the whole
/// `clip`, `POPUP_DISMISS_Z`) and each rectangle of `rects` (trigger and
/// levels) at `POPUP_Z`.
pub(crate) fn push_popup_hit_boxes(
    id: WidgetId,
    clip: LayoutRect,
    rects: impl IntoIterator<Item = LayoutRect>,
    hits: &mut Vec<WidgetHitBox>,
) {
    use crate::popup_host::{POPUP_DISMISS_Z, POPUP_Z};
    hits.push(WidgetHitBox {
        geometry: None,
        id,
        rect: clip,
        clip,
        z_layer: POPUP_DISMISS_Z,
        is_focusable: true,
    });
    for r in rects {
        hits.push(WidgetHitBox {
            geometry: None,
            id,
            rect: r.intersect(clip),
            clip,
            z_layer: POPUP_Z,
            is_focusable: true,
        });
    }
}
