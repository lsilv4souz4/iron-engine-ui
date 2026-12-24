//! # iron-components-pickers
//!
//! Material Design 3 pickers of Iron Engine UI, moved out of
//! `iron-components`: the date, time and date range pickers, the
//! wheels, the date, time and date range fields, the tonal color picker, the
//! spectrum picker and the color field.
//!
//! `iron-components` re-exports every module at its old path
//! (`crate::widgets::pickers`, `crate::widgets::date_field`,
//! …) and every item (`crate::widgets::Md3DatePicker`, …), so
//! applications keep using those.
//!
//! **Depends on:** //! `iron-controls` (text field, number field, popover, state observer),
//! `iron-engine-core` (widget trait, layout, scene, events, locale), `md3-design`
//! (component metrics, colors, calendar and dial engines), `md3-icons`
//! (symbols).

/// The one forwarding of a text field with a popover (the date,
/// time, range and color fields) to its `popover` and `marks` fields.
///
/// Each field writes only `layout`, `render`, `tick`, `handle_event` and
/// `dispatch_event_to_target`. Everything else comes from here, Back and
/// Escape included (`dismiss_active_modal`, `predictive_back`,
/// `modal_stamp`): the trait defaults walk the children and never reach
/// the popover's own answer, so a field that forwarded by hand and forgot
/// them left its picker open on Back. One list for every field means one
/// field cannot forget what another forwards.
macro_rules! popover_field_widget {
    () => {
        fn id(&self) -> ::iron_engine_core::core::widget::WidgetId {
            self.popover.id()
        }
        iron_controls::autofocus!(widget delegate |this| this.popover);
        fn paint_effects(
            &self,
        ) -> Option<&std::sync::Arc<::iron_engine_core::scene::GroupEffects>> {
            self.popover.paint_effects()
        }
        fn cursor_at(
            &self,
            point: ::iron_engine_core::core::coords::LogicalPoint,
            rect: ::iron_engine_core::layout::engine::LayoutRect,
        ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
            self.popover.cursor_at(point, rect)
        }
        fn render_text(
            &self,
            rect: ::iron_engine_core::layout::engine::LayoutRect,
            clip: ::iron_engine_core::layout::engine::LayoutRect,
            theme: &::iron_engine_core::core::theme::ThemeManager,
            out: &mut Vec<::iron_engine_core::core::widget::TextDrawCommand>,
        ) {
            self.popover.render_text(rect, clip, theme, out);
        }
        fn children(&self) -> &[Box<dyn ::iron_engine_core::core::widget::Widget>] {
            self.popover.children()
        }
        fn children_mut(&mut self) -> &mut [Box<dyn ::iron_engine_core::core::widget::Widget>] {
            self.popover.children_mut()
        }
        fn child_paint_offset(&self) -> (f32, f32) {
            self.popover.child_paint_offset()
        }
        fn semantic_children(&self) -> Vec<&dyn ::iron_engine_core::core::widget::Widget> {
            self.popover.semantic_children()
        }
        fn visit_semantic_children<'a>(
            &'a self,
            visit: &mut dyn FnMut(
                &'a dyn ::iron_engine_core::core::widget::Widget,
            ) -> std::ops::ControlFlow<()>,
        ) {
            self.popover.visit_semantic_children(visit);
        }
        fn visit_children_mut<'a>(
            &'a mut self,
            visit: &mut dyn FnMut(&'a mut (dyn ::iron_engine_core::core::widget::Widget + 'static)),
        ) {
            self.popover.visit_children_mut(visit);
        }
        fn is_hit_testable(&self) -> bool {
            self.popover.is_hit_testable()
        }
        fn is_focusable(&self) -> bool {
            self.popover.is_focusable()
        }
        fn z_layer(&self) -> u32 {
            self.popover.z_layer()
        }
        fn ime_caret_area(
            &self,
            rect: ::iron_engine_core::layout::engine::LayoutRect,
        ) -> Option<::iron_engine_core::layout::engine::LayoutRect> {
            self.popover.ime_caret_area(rect)
        }
        fn text_input_traits(
            &self,
        ) -> Option<::iron_engine_core::core::text_input::TextInputTraits> {
            self.popover.text_input_traits()
        }
        fn prepare_layout(
            &mut self,
            boxes: &::iron_engine_core::layout::engine::LayoutBoxes,
        ) -> bool {
            self.popover.prepare_layout(boxes)
        }
        fn update_layout_boxes(
            &mut self,
            boxes: &::iron_engine_core::layout::engine::LayoutBoxes,
        ) {
            self.popover.update_layout_boxes(boxes);
        }
        fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
            self.popover.set_wakeup_notifier(wakeup);
        }
        fn requires_ordered_paint(&self) -> bool {
            self.popover.requires_ordered_paint()
        }
        fn ordered_paint(
            &self,
            rect: ::iron_engine_core::layout::engine::LayoutRect,
            clip: ::iron_engine_core::layout::engine::LayoutRect,
            theme: &::iron_engine_core::core::theme::ThemeManager,
            primitives: &[::iron_engine_core::scene::instance::GpuPrimitiveInstance],
            text: &[::iron_engine_core::core::widget::TextDrawCommand],
            overlay: bool,
            out: &mut Vec<::iron_engine_core::scene::paint::PaintCommand>,
        ) {
            self.popover
                .ordered_paint(rect, clip, theme, primitives, text, overlay, out);
        }
        fn has_open_popup(&self) -> bool {
            self.popover.has_open_popup()
        }
        fn dismiss_active_modal(&mut self) -> bool {
            self.marks.mark(
                ::iron_engine_core::core::dirty::Dirty::PAINT
                    | ::iron_engine_core::core::dirty::Dirty::TEXT,
            );
            self.popover.dismiss_active_modal()
        }
        fn predictive_back(&mut self, progress: Option<f32>) -> bool {
            self.marks.mark(
                ::iron_engine_core::core::dirty::Dirty::PAINT
                    | ::iron_engine_core::core::dirty::Dirty::TEXT,
            );
            self.popover.predictive_back(progress)
        }
        fn modal_stamp(&self) -> u64 {
            self.popover.modal_stamp()
        }
        fn overlay_uses_window_viewport(&self) -> bool {
            self.popover.overlay_uses_window_viewport()
        }
        fn dirty_flags(&self) -> Option<&::iron_engine_core::core::dirty::DirtyFlags> {
            Some(self.marks.flags())
        }
        fn retained_layout(&self) -> bool {
            true
        }
        fn layout_clean(&self) -> bool {
            self.marks.clean(&self.popover)
        }
        fn tick_idle(&self) -> bool {
            self.marks.idle(&self.popover)
        }
        /// The inner text field says its public fields change the look without
        /// a mark, so the paint is made again every frame.
        fn retains_paint(&self) -> bool {
            false
        }
        fn set_reduced_motion(&mut self, reduced: bool) {
            self.marks.mark(
                ::iron_engine_core::core::dirty::Dirty::PAINT
                    | ::iron_engine_core::core::dirty::Dirty::TEXT,
            );
            self.popover.set_reduced_motion(reduced);
        }
        fn render_overlay(
            &self,
            rect: ::iron_engine_core::layout::engine::LayoutRect,
            clip: ::iron_engine_core::layout::engine::LayoutRect,
            theme: &::iron_engine_core::core::theme::ThemeManager,
            out: &mut Vec<::iron_engine_core::scene::instance::GpuPrimitiveInstance>,
        ) {
            self.popover.render_overlay(rect, clip, theme, out);
        }
        fn render_overlay_text(
            &self,
            rect: ::iron_engine_core::layout::engine::LayoutRect,
            clip: ::iron_engine_core::layout::engine::LayoutRect,
            theme: &::iron_engine_core::core::theme::ThemeManager,
            out: &mut Vec<::iron_engine_core::core::widget::TextDrawCommand>,
        ) {
            self.popover.render_overlay_text(rect, clip, theme, out);
        }
        fn collect_overlay_hit_boxes(
            &self,
            rect: ::iron_engine_core::layout::engine::LayoutRect,
            clip: ::iron_engine_core::layout::engine::LayoutRect,
            hits: &mut Vec<::iron_engine_core::core::interaction::WidgetHitBox>,
            boxes: &mut ::iron_engine_core::layout::engine::LayoutBoxes,
        ) {
            self.popover
                .collect_overlay_hit_boxes(rect, clip, hits, boxes);
        }
        fn accessibility_node(
            &self,
            rect: ::iron_engine_core::layout::engine::LayoutRect,
        ) -> Option<::iron_engine_core::core::accessibility::AccessibleNode> {
            self.popover.accessibility_node(rect)
        }
        fn virtual_accessibility_nodes(
            &self,
            rect: ::iron_engine_core::layout::engine::LayoutRect,
        ) -> Vec<::iron_engine_core::core::accessibility::AccessibleNode> {
            self.popover.virtual_accessibility_nodes(rect)
        }
        fn collect_layout_diagnostics(
            &self,
            out: &mut Vec<(
                ::iron_engine_core::core::widget::WidgetId,
                ::iron_engine_core::layout::engine::LayoutStabilization,
            )>,
        ) {
            self.popover.collect_layout_diagnostics(out);
        }
    };
}

/// What a picker last drew from its public fields. The pickers keep
/// public fields that apps and the fields around them write directly (the
/// year, the selected date, the hours, the color), with no mark; the paint is
/// still retained: the picker is not layout-clean while its paint key differs
/// from the one noted, and the layout that follows marks the repaint.
/// Bookkeeping, not state: every value compares equal.
#[derive(Debug, Clone, Default)]
pub(crate) struct PaintKey(std::cell::Cell<Option<u64>>);

impl PartialEq for PaintKey {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl PaintKey {
    /// The key noted is `key`.
    pub(crate) fn matches(&self, key: u64) -> bool {
        self.0.get() == Some(key)
    }
    /// Notes `key`; `true` when it differs from the one noted before.
    pub(crate) fn note(&self, key: u64) -> bool {
        self.0.replace(Some(key)) != Some(key)
    }
}

/// Margin on each side of the day grid of a picker `width` dp wide: `margin`
/// when the seven columns are a touch target wide with it. A narrower picker
/// gives the margin to the columns first, down to none; the circle of a day
/// is smaller than its cell, so it still stands off the edge.
pub(crate) fn day_grid_margin(width: f32, touch: f32, margin: f32) -> f32 {
    ((width - 7.0 * touch) * 0.5).min(margin).max(0.0)
}

pub mod color_field;
pub mod color_picker;
pub mod date_field;
pub mod date_range_picker;
pub mod limits;
pub mod pickers;
pub mod spectrum_picker;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod day_grid_tests {
    use super::date_range_picker::Md3DateRangePicker;
    use super::pickers::Md3DatePicker;
    use iron_engine_core::js::events::{DomEvent, DomEventKind};
    use iron_engine_core::layout::engine::LayoutRect;

    /// First and last cell of the first week in both pickers.
    fn weeks(width: f32) -> [(LayoutRect, LayoutRect); 2] {
        let rect = LayoutRect::new(10.0, 20.0, width, 600.0);
        let date = Md3DatePicker::new(2026, 10);
        let range = Md3DateRangePicker::new(2026, 10);
        [
            (
                date.day_bounds(rect, 0).unwrap(),
                date.day_bounds(rect, 6).unwrap(),
            ),
            (
                range.day_bounds(rect, 0).unwrap(),
                range.day_bounds(rect, 6).unwrap(),
            ),
        ]
    }

    #[test]
    fn the_margins_give_way_to_48_dp_days() {
        // (picker width, day width, margin)
        for (width, day, margin) in [
            (360.0, 48.0, 12.0),
            (347.0, 48.0, 5.5),
            (336.0, 48.0, 0.0),
            (296.0, 296.0 / 7.0, 0.0),
            (420.0, 396.0 / 7.0, 12.0),
        ] {
            for (first, last) in weeks(width) {
                assert!((first.width - day).abs() < 0.01, "{width}: {first:?}");
                assert!((first.x - 10.0 - margin).abs() < 0.01, "{width}: {first:?}");
                let end = last.x + last.width + margin;
                assert!((end - 10.0 - width).abs() < 0.01, "{width}: {last:?}");
            }
        }
    }

    #[test]
    fn a_press_on_the_first_dp_of_a_narrow_grid_takes_its_day() {
        use iron_engine_core::core::widget::Widget;
        let rect = LayoutRect::new(0.0, 0.0, 296.0, 600.0);
        let mut date = Md3DatePicker::new(2026, 10);
        let grid = date.get_month_grid();
        for index in [7, 13] {
            let cell = date.day_bounds(rect, index).unwrap();
            let x = if index == 7 { 1.0 } else { 295.0 };
            let y = cell.y + cell.height * 0.5;
            date.handle_event(&DomEvent::with_coords(DomEventKind::Click, x, y), rect);
            assert_eq!(date.selected_date, Some(grid.cells[index]));
        }
    }
}
