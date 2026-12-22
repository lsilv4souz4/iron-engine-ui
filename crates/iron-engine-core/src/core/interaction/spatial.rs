//! Geometric arrow-key navigation (TV and remote-control style).
//!
//! When [`InteractionManager::set_spatial_navigation`] is on, an arrow key
//! without modifiers goes first to the focused widget, as always: text
//! fields, sliders, lists, grids, menus and groups keep their own arrows.
//! Only an arrow it ignores moves the focus by geometry, to the best
//! focusable widget in that direction ([`spatial_target`]), like Android TV,
//! tvOS and the CSS spatial navigation draft:
//!
//! 1. candidates are the Tab order of the active focus scope, so the focus
//!    never leaves the modal on top, and focusable widgets scrolled out of
//!    view take part;
//! 2. a candidate must lie beyond the focused widget in that direction;
//! 3. candidates whose projection on the other axis overlaps the focused
//!    widget's come first (the same row for Left/Right, the same column for
//!    Up/Down); then the shortest distance; then reading order (the Tab
//!    order), so the choice is deterministic.
//!
//! The new focus is revealed like a Tab move (`Widget::request_keyboard_reveal`,
//! which scroll views serve with `ScrollController::scroll_into_view`) and
//! announced by the accessibility tree as any focus change. With nowhere to
//! go, the arrow reaches the root as before (a scroll view scrolls). While a
//! text field edits, Left and Right never leave it.

use super::*;
use crate::core::keyboard::vk;
use crate::layout::engine::LayoutBoxes;

/// Direction of an arrow key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpatialDirection {
    /// Left arrow.
    Left,
    /// Up arrow.
    Up,
    /// Right arrow.
    Right,
    /// Down arrow.
    Down,
}

impl SpatialDirection {
    /// The direction of a bare arrow `KeyDown` (no Shift, Ctrl or Alt).
    pub fn from_event(event: &DomEvent) -> Option<Self> {
        match event.kind {
            crate::js::events::DomEventKind::KeyDown {
                key_code,
                shift: false,
                ctrl: false,
                alt: false,
            } => Self::from_key_code(key_code),
            _ => None,
        }
    }

    /// The direction of DOM key code 37 to 40.
    pub fn from_key_code(key_code: u32) -> Option<Self> {
        match key_code {
            vk::ArrowLeft => Some(Self::Left),
            vk::ArrowUp => Some(Self::Up),
            vk::ArrowRight => Some(Self::Right),
            vk::ArrowDown => Some(Self::Down),
            _ => None,
        }
    }

    /// Left or Right.
    pub fn is_horizontal(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

/// Edges closer than this (dp) count as touching.
const TOLERANCE: f32 = 0.5;

/// The best of `candidates` (id and window rect, in reading order) to move
/// to from `from` in `direction`, or `None` when nothing lies that way.
/// Rules in the module docs; empty candidate rects are skipped.
pub fn spatial_target(
    from: LayoutRect,
    direction: SpatialDirection,
    candidates: impl IntoIterator<Item = (WidgetId, LayoutRect)>,
) -> Option<WidgetId> {
    // Along the movement: (start, end) of an interval, sign flipped for
    // Left/Up so "beyond" is always "greater".
    let along = |r: &LayoutRect| match direction {
        SpatialDirection::Right => (r.x, r.x + r.width),
        SpatialDirection::Left => (-(r.x + r.width), -r.x),
        SpatialDirection::Down => (r.y, r.y + r.height),
        SpatialDirection::Up => (-(r.y + r.height), -r.y),
    };
    let across = |r: &LayoutRect| {
        if direction.is_horizontal() {
            (r.y, r.y + r.height)
        } else {
            (r.x, r.x + r.width)
        }
    };
    let (f_start, f_end) = along(&from);
    let (f_low, f_high) = across(&from);
    let f_center = (f_low + f_high) * 0.5;
    let quantize = |v: f32| (v * 100.0).round() as i64;
    let mut best: Option<((u8, i64, i64, usize), WidgetId)> = None;
    for (order, (id, rect)) in candidates.into_iter().enumerate() {
        if rect.is_empty() || rect == from {
            continue;
        }
        let (c_start, c_end) = along(&rect);
        // Beyond: both edges past the focused ones and the center too.
        if c_start <= f_start + TOLERANCE
            || c_end <= f_end + TOLERANCE
            || c_start + c_end <= f_start + f_end
        {
            continue;
        }
        let gap = (c_start - f_end).max(0.0);
        let (c_low, c_high) = across(&rect);
        let overlap = f_high.min(c_high) - f_low.max(c_low);
        let key = if overlap > TOLERANCE {
            let offset = ((c_low + c_high) * 0.5 - f_center).abs();
            (0, quantize(gap), quantize(offset), order)
        } else {
            // Diagonal neighbours: the sideways gap weighs double.
            let side = (-overlap).max(0.0);
            (1, quantize(gap + 2.0 * side), quantize(side), order)
        };
        if best.as_ref().is_none_or(|(b, _)| key < *b) {
            best = Some((key, id));
        }
    }
    best.map(|(_, id)| id)
}

impl InteractionManager {
    /// An arrow key with spatial navigation on (see the module
    /// docs). The focused widget first; then the focus moves by geometry;
    /// with nowhere to go, the root gets the key as before.
    pub(super) fn spatial_arrow(
        &mut self,
        direction: SpatialDirection,
        event: &DomEvent,
        root: &mut Box<dyn Widget>,
        boxes: &[WidgetHitBox],
        box_map: &LayoutBoxes,
        scope: Option<&KeyboardFocusScope>,
    ) -> EventResponse {
        let focused = self
            .focused_widget
            .and_then(|id| box_map.get(&id).map(|r| (id, *r)));
        let mut keeps_arrow = false;
        if let Some((id, rect)) = focused {
            let response = Self::dispatch_to_widget(root, id, event, rect);
            if response != EventResponse::Ignored {
                self.apply_focus_request(root, boxes, box_map);
                return response;
            }
            // A text field keeps Left and Right even at the ends of its text.
            keeps_arrow = direction.is_horizontal()
                && crate::core::widget::find_widget(root.as_ref(), id)
                    .is_some_and(|w| w.ime_caret_area(rect).is_some());
        }
        if !keeps_arrow {
            let order = Self::tab_order(root.as_ref(), boxes, box_map, scope);
            let rect_of = |id: WidgetId| {
                box_map
                    .get(&id)
                    .copied()
                    .or_else(|| boxes.iter().find(|h| h.id == id).map(|h| h.rect))
            };
            let next = match focused {
                Some((id, from)) => spatial_target(
                    from,
                    direction,
                    order
                        .iter()
                        .filter(|c| **c != id)
                        .filter_map(|c| rect_of(*c).map(|r| (*c, r))),
                ),
                // Nothing focused yet: the first widget in reading order.
                None => order.first().copied(),
            };
            if let Some(next) = next {
                self.set_keyboard_focus(Some(next), root, box_map);
                if root.request_keyboard_reveal(next) {
                    self.pending_reveal = Some(next);
                }
                return EventResponse::Consumed;
            }
        }
        let root_rect = box_map.get(&root.id()).copied().unwrap_or_default();
        let response = root.handle_event(event, root_rect);
        self.apply_focus_request(root, boxes, box_map);
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Vec<(WidgetId, LayoutRect)> {
        // 3 x 2 grid of 40 x 40 cells, 10 apart, in reading order.
        (0..6)
            .map(|i| {
                let (col, row) = (i % 3, i / 3);
                (
                    WidgetId(100 + i as u64),
                    LayoutRect::new(col as f32 * 50.0, row as f32 * 50.0, 40.0, 40.0),
                )
            })
            .collect()
    }

    fn rect(cells: &[(WidgetId, LayoutRect)], i: usize) -> LayoutRect {
        cells.get(i).map(|c| c.1).unwrap_or_default()
    }

    #[test]
    fn grid_moves_to_the_neighbour_in_each_direction() {
        let cells = grid();
        let go = |i, d| spatial_target(rect(&cells, i), d, cells.iter().copied());
        assert_eq!(go(0, SpatialDirection::Right), Some(WidgetId(101)));
        assert_eq!(go(1, SpatialDirection::Down), Some(WidgetId(104)));
        assert_eq!(go(4, SpatialDirection::Left), Some(WidgetId(103)));
        assert_eq!(go(3, SpatialDirection::Up), Some(WidgetId(100)));
        assert_eq!(go(2, SpatialDirection::Right), None, "the edge");
        assert_eq!(go(0, SpatialDirection::Up), None);
    }

    #[test]
    fn overlap_beats_a_closer_diagonal_and_ties_follow_reading_order() {
        let from = LayoutRect::new(0.0, 0.0, 40.0, 40.0);
        let diagonal = (WidgetId(1), LayoutRect::new(45.0, 45.0, 40.0, 40.0));
        let far_same_row = (WidgetId(2), LayoutRect::new(200.0, 20.0, 40.0, 40.0));
        assert_eq!(
            spatial_target(from, SpatialDirection::Right, [diagonal, far_same_row]),
            Some(WidgetId(2))
        );
        // Two equal candidates (above and below the row's center): the first
        // in reading order wins.
        let a = (WidgetId(3), LayoutRect::new(50.0, -10.0, 40.0, 40.0));
        let b = (WidgetId(4), LayoutRect::new(50.0, 10.0, 40.0, 40.0));
        assert_eq!(
            spatial_target(from, SpatialDirection::Right, [a, b]),
            Some(WidgetId(3))
        );
        assert_eq!(
            spatial_target(from, SpatialDirection::Right, [b, a]),
            Some(WidgetId(4))
        );
    }

    #[test]
    fn containers_and_overlapping_rects_are_not_beyond() {
        let from = LayoutRect::new(10.0, 10.0, 40.0, 40.0);
        let around = (WidgetId(1), LayoutRect::new(0.0, 0.0, 300.0, 300.0));
        assert_eq!(
            spatial_target(from, SpatialDirection::Right, [around]),
            None
        );
        assert_eq!(
            SpatialDirection::from_key_code(39),
            Some(SpatialDirection::Right)
        );
        assert_eq!(SpatialDirection::from_key_code(13), None);
    }
}
