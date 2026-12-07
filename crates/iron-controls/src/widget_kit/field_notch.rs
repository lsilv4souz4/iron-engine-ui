//! Geometry shared by the text fields: the one-line floating label and the gap
//! it cuts in the top outline.

use iron_engine_core::core::metrics::TypeStyle;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::text::layout::{ellipsize_weighted, TextLayout};

/// Padding of each side that the floating label stays inside, in dp.
const LABEL_PADDING: f32 = 16.0;
/// Distance from the field edge to the start of the label notch, in dp.
const NOTCH_INSET: f32 = 12.0;
/// Space the notch leaves around the label, in dp.
const NOTCH_MARGIN: f32 = 8.0;

/// The floating label of an outlined field `width` dp wide as one line: the
/// whole first line, or its start and an ellipsis, inside the padding of each
/// side. M3 never wraps the label of a field.
pub fn floating_label_line(label: &str, style: &TypeStyle, width: f32) -> String {
    ellipsize_weighted(
        label.lines().next().unwrap_or_default(),
        style.size,
        style.weight,
        (width - 2.0 * LABEL_PADDING).max(0.0),
    )
}

/// The gap the floating `label` cuts in the top outline of a field `rect`:
/// 4 dp each side of the label, never past the 12 dp before each corner. At the
/// right edge in RTL. `None` when the label is empty or does not fit.
pub fn outline_notch(
    rect: LayoutRect,
    label: &str,
    style: &TypeStyle,
    rtl: bool,
) -> Option<(f32, f32)> {
    let shown = floating_label_line(label, style, rect.width);
    if shown.is_empty() {
        return None;
    }
    let width = TextLayout::shape_styled(&shown, style).width;
    let start = rect.x + NOTCH_INSET;
    let end = (start + width + NOTCH_MARGIN).min(rect.x + rect.width - NOTCH_INSET);
    if end <= start {
        return None;
    }
    Some(if rtl {
        let right = rect.x + rect.width;
        (right - (end - rect.x), right - (start - rect.x))
    } else {
        (start, end)
    })
}
