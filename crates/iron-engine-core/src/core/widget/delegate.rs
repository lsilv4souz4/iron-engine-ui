//! One delegation for the transparent wrappers, the widgets that are
//! their inner widget's node (same id, same children, same box): an observer,
//! a gesture area, an animation, a popup host around its anchor.
//!
//! Each wrapper used to forward the [`Widget`](super::Widget) methods by hand,
//! and each missed different ones (the text of a section, the open popup of
//! a host, the retained layout of another): a missed method silently falls
//! back to the trait default, which for a wrapper is wrong. [`delegate_widget!`]
//! forwards **every** method of the trait to the inner widget except the ones
//! the wrapper writes, and a test compares its list with the trait's, so a new
//! trait method that is not forwarded fails the build of the tests.
//!
//! [`delegate_widget!`]: crate::delegate_widget

use super::Widget;

/// The inner widget of a transparent wrapper as a `dyn Widget`, for
/// [`delegate_widget!`](crate::delegate_widget)'s `visit_children`: a
/// concrete widget or a boxed one.
pub trait AsWidget {
    /// The widget itself.
    fn as_widget(&self) -> &dyn Widget;
    /// The widget itself, mutable.
    fn as_widget_mut(&mut self) -> &mut (dyn Widget + 'static);
}

impl<T: Widget + 'static> AsWidget for T {
    fn as_widget(&self) -> &dyn Widget {
        self
    }
    fn as_widget_mut(&mut self) -> &mut (dyn Widget + 'static) {
        self
    }
}

impl AsWidget for Box<dyn Widget> {
    fn as_widget(&self) -> &dyn Widget {
        self.as_ref()
    }
    fn as_widget_mut(&mut self) -> &mut (dyn Widget + 'static) {
        self.as_mut()
    }
}

/// Implements, inside `impl Widget for Wrapper`, every [`Widget`] method by
/// forwarding it to the field `$inner`, except the methods written inside
/// the macro, which are kept as written.
///
/// ```text
/// impl Widget for Md3Shake {
///     iron_engine_core::delegate_widget! {
///         inner;
///         fn paint_transform(&self, rect: LayoutRect) -> Affine2 { self.offset(rect) }
///         fn tick(&mut self, dt: f32) -> bool { self.spring.tick(dt) | self.inner.tick(dt) }
///     }
/// }
/// ```
///
/// The wrapper is its inner widget's node: same id, children, box, focus and
/// accessibility; `visit_children` yields the inner widget itself, so
/// generic finders see through the wrapper.
///
/// Writing a method also stops the forwarding of the methods whose meaning
/// depends on it, which then keep the trait's default (the safe one) unless
/// they are written too:
///
/// - `handle_event`: `dispatch_event_to_target` (the default calls the
///   wrapper's `handle_event`; forwarding would skip it);
/// - `tick`: `tick_idle` (an idle inner widget says nothing of the
///   wrapper's own animation);
/// - `layout`: `retained_layout` and `layout_clean`;
/// - `prepare_layout`, `update_layout_boxes`, `child_paint_offset`:
///   `ignores_position`;
/// - `layout`, `child_paint_offset`: `scroll_marks`;
/// - `dirty_flags`: `mark_dirty`;
/// - `render`, `render_text` (the base paint, which is retained):
///   `retains_paint` answers `false` (the wrapper paints state of its own:
///   once it marks every change to it, it says so by writing
///   `retains_paint`);
/// - `render`, `render_text`, `render_overlay`, `render_overlay_text`,
///   `render_raised`, `render_raised_text`, `child_paint_offset`,
///   `clips_children`: `paint_subtree_cacheable`;
/// - `paint_effects`: `requires_ordered_paint`;
/// - `modal_stamp`: `top_modal_stamp`;
/// - `accessibility_node`: `accessible_node`;
/// - `children`: `semantic_children`; `children`, `semantic_children`:
///   `visit_semantic_children`; `children`, `semantic_children`,
///   `visit_semantic_children`: `visit_children` (which then visits the
///   wrapper's own children, not the inner widget); `children_mut`:
///   `visit_children_mut`.
#[macro_export]
macro_rules! delegate_widget {
    ($inner:ident; $($items:tt)*) => {
        $crate::__delegate_widget!(@munch $inner [] [] $($items)*);
    };
    ($inner:ident) => {
        $crate::__delegate_widget!(@munch $inner [] []);
    };
}

/// The machinery of [`delegate_widget!`](crate::delegate_widget).
#[doc(hidden)]
#[macro_export]
macro_rules! __delegate_widget {
    // Reads the methods the wrapper writes, one per step, keeping their names.
    (@munch $f:ident [$($names:ident)*] [$($out:tt)*]
        $(#[$m:meta])*
        fn $name:ident $(<$($lt:lifetime),*>)? ($($args:tt)*) $(-> $ret:ty)? $body:block
        $($rest:tt)*
    ) => {
        $crate::__delegate_widget!(@munch $f [$($names)* $name] [
            $($out)* $(#[$m])* fn $name $(<$($lt),*>)? ($($args)*) $(-> $ret)? $body
        ] $($rest)*);
    };
    (@munch $f:ident [$($names:ident)*] [$($out:tt)*]) => {
        $($out)*
        $crate::__delegate_widget!(@forward $f [$($names)*]);
    };

    // `@unless [written] name { code }`: the code, unless `name` was written.
    (@unless [] $m:ident { $($c:tt)* }) => { $($c)* };
    (@unless [dirty_flags $($r:ident)*] dirty_flags $c:tt) => {};
    (@unless [mark_dirty $($r:ident)*] mark_dirty $c:tt) => {};
    (@unless [retained_layout $($r:ident)*] retained_layout $c:tt) => {};
    (@unless [layout_clean $($r:ident)*] layout_clean $c:tt) => {};
    (@unless [paints_self $($r:ident)*] paints_self $c:tt) => {};
    (@unless [retains_paint $($r:ident)*] retains_paint $c:tt) => {};
    (@unless [renders_out_of_sight $($r:ident)*] renders_out_of_sight $c:tt) => {};
    (@unless [paint_subtree_cacheable $($r:ident)*] paint_subtree_cacheable $c:tt) => {};
    (@unless [tick_idle $($r:ident)*] tick_idle $c:tt) => {};
    (@unless [ignores_position $($r:ident)*] ignores_position $c:tt) => {};
    (@unless [scroll_marks $($r:ident)*] scroll_marks $c:tt) => {};
    (@unless [requires_ordered_paint $($r:ident)*] requires_ordered_paint $c:tt) => {};
    (@unless [visit_semantic_children $($r:ident)*] visit_semantic_children $c:tt) => {};
    (@unless [child_paint_offset $($r:ident)*] child_paint_offset $c:tt) => {};
    (@unless [clips_children $($r:ident)*] clips_children $c:tt) => {};
    (@unless [paint_transform $($r:ident)*] paint_transform $c:tt) => {};
    (@unless [paint_projection $($r:ident)*] paint_projection $c:tt) => {};
    (@unless [paint_opacity $($r:ident)*] paint_opacity $c:tt) => {};
    (@unless [paint_effects $($r:ident)*] paint_effects $c:tt) => {};
    (@unless [ordered_paint $($r:ident)*] ordered_paint $c:tt) => {};
    (@unless [visit_children $($r:ident)*] visit_children $c:tt) => {};
    (@unless [visit_children_mut $($r:ident)*] visit_children_mut $c:tt) => {};
    (@unless [on_descendant_closed $($r:ident)*] on_descendant_closed $c:tt) => {};
    (@unless [is_close_boundary $($r:ident)*] is_close_boundary $c:tt) => {};
    (@unless [last_paint_transform $($r:ident)*] last_paint_transform $c:tt) => {};
    (@unless [has_open_popup $($r:ident)*] has_open_popup $c:tt) => {};
    (@unless [prepare_layout $($r:ident)*] prepare_layout $c:tt) => {};
    (@unless [set_wakeup_notifier $($r:ident)*] set_wakeup_notifier $c:tt) => {};
    (@unless [id $($r:ident)*] id $c:tt) => {};
    (@unless [layout $($r:ident)*] layout $c:tt) => {};
    (@unless [render $($r:ident)*] render $c:tt) => {};
    (@unless [scoped_theme $($r:ident)*] scoped_theme $c:tt) => {};
    (@unless [render_text $($r:ident)*] render_text $c:tt) => {};
    (@unless [ime_caret_area $($r:ident)*] ime_caret_area $c:tt) => {};
    (@unless [text_input_traits $($r:ident)*] text_input_traits $c:tt) => {};
    (@unless [cursor_at $($r:ident)*] cursor_at $c:tt) => {};
    (@unless [passes_unhandled_keys $($r:ident)*] passes_unhandled_keys $c:tt) => {};
    (@unless [handle_event $($r:ident)*] handle_event $c:tt) => {};
    (@unless [children $($r:ident)*] children $c:tt) => {};
    (@unless [semantic_children $($r:ident)*] semantic_children $c:tt) => {};
    (@unless [keyboard_focus_scope $($r:ident)*] keyboard_focus_scope $c:tt) => {};
    (@unless [dismiss_active_modal $($r:ident)*] dismiss_active_modal $c:tt) => {};
    (@unless [predictive_back $($r:ident)*] predictive_back $c:tt) => {};
    (@unless [request_keyboard_reveal $($r:ident)*] request_keyboard_reveal $c:tt) => {};
    (@unless [collect_scroll_focus_candidates $($r:ident)*] collect_scroll_focus_candidates $c:tt) => {};
    (@unless [collect_layout_diagnostics $($r:ident)*] collect_layout_diagnostics $c:tt) => {};
    (@unless [handle_global_shortcut $($r:ident)*] handle_global_shortcut $c:tt) => {};
    (@unless [children_mut $($r:ident)*] children_mut $c:tt) => {};
    (@unless [is_hit_testable $($r:ident)*] is_hit_testable $c:tt) => {};
    (@unless [focus_ring $($r:ident)*] focus_ring $c:tt) => {};
    (@unless [focus_ring_of $($r:ident)*] focus_ring_of $c:tt) => {};
    (@unless [is_focusable $($r:ident)*] is_focusable $c:tt) => {};
    (@unless [wants_tab $($r:ident)*] wants_tab $c:tt) => {};
    (@unless [autofocus_target $($r:ident)*] autofocus_target $c:tt) => {};
    (@unless [visit_focus_parts $($r:ident)*] visit_focus_parts $c:tt) => {};
    (@unless [z_layer $($r:ident)*] z_layer $c:tt) => {};
    (@unless [overlay_is_modal $($r:ident)*] overlay_is_modal $c:tt) => {};
    (@unless [overlay_above_modals $($r:ident)*] overlay_above_modals $c:tt) => {};
    (@unless [modal_stamp $($r:ident)*] modal_stamp $c:tt) => {};
    (@unless [top_modal_stamp $($r:ident)*] top_modal_stamp $c:tt) => {};
    (@unless [overlay_uses_window_viewport $($r:ident)*] overlay_uses_window_viewport $c:tt) => {};
    (@unless [render_overlay $($r:ident)*] render_overlay $c:tt) => {};
    (@unless [render_overlay_text $($r:ident)*] render_overlay_text $c:tt) => {};
    (@unless [is_stacking_context $($r:ident)*] is_stacking_context $c:tt) => {};
    (@unless [raised_materials $($r:ident)*] raised_materials $c:tt) => {};
    (@unless [render_raised $($r:ident)*] render_raised $c:tt) => {};
    (@unless [render_raised_text $($r:ident)*] render_raised_text $c:tt) => {};
    (@unless [on_child_event_handled $($r:ident)*] on_child_event_handled $c:tt) => {};
    (@unless [accessibility_node $($r:ident)*] accessibility_node $c:tt) => {};
    (@unless [virtual_accessibility_nodes $($r:ident)*] virtual_accessibility_nodes $c:tt) => {};
    (@unless [accessible_node $($r:ident)*] accessible_node $c:tt) => {};
    (@unless [update_layout_boxes $($r:ident)*] update_layout_boxes $c:tt) => {};
    (@unless [active_capture_widget $($r:ident)*] active_capture_widget $c:tt) => {};
    (@unless [set_reduced_motion $($r:ident)*] set_reduced_motion $c:tt) => {};
    (@unless [tick $($r:ident)*] tick $c:tt) => {};
    (@unless [collect_overlay_hit_boxes $($r:ident)*] collect_overlay_hit_boxes $c:tt) => {};
    (@unless [dispatch_event_to_target $($r:ident)*] dispatch_event_to_target $c:tt) => {};
    (@unless [$h:ident $($r:ident)*] $m:ident $c:tt) => {
        $crate::__delegate_widget!(@unless [$($r)*] $m $c);
    };

    // `@unless_any [written] [names] { code }`: the code, unless one of
    // `names` was written.
    (@unless_any $w:tt [] { $($c:tt)* }) => { $($c)* };
    (@unless_any $w:tt [$m:ident $($ms:ident)*] $c:tt) => {
        $crate::__delegate_widget!(@unless $w $m {
            $crate::__delegate_widget!(@unless_any $w [$($ms)*] $c);
        });
    };
    // `@written [written] name { code }`: the code, if `name` was written
    // (only for the painting methods, which `@paints_own` asks about).
    (@written [] $m:ident $c:tt) => {};
    (@written [render $($r:ident)*] render { $($c:tt)* }) => { $($c)* };
    (@written [render_text $($r:ident)*] render_text { $($c:tt)* }) => { $($c)* };
    (@written [$h:ident $($r:ident)*] $m:ident $c:tt) => {
        $crate::__delegate_widget!(@written [$($r)*] $m $c);
    };
    // `@first_written [written] [names] { code }`: the code once, if one of
    // `names` was written.
    (@first_written $w:tt [] $c:tt) => {};
    (@first_written $w:tt [$m:ident $($ms:ident)*] $c:tt) => {
        $crate::__delegate_widget!(@written $w $m $c);
        $crate::__delegate_widget!(@unless $w $m {
            $crate::__delegate_widget!(@first_written $w [$($ms)*] $c);
        });
    };
    // `@paints_own [written] { yes } { no }`: `yes` when the wrapper writes
    // `render` or `render_text` (its base paint, the one retained), else `no`.
    (@paints_own $w:tt $yes:tt $no:tt) => {
        $crate::__delegate_widget!(@first_written $w [render render_text] $yes);
        $crate::__delegate_widget!(@unless_any $w [render render_text] $no);
    };

    // The forwarding of every method of the trait. Kept in the trait's
    // order; `tests::every_method_is_forwarded` holds the two lists equal.
    (@forward $f:ident $w:tt) => {
        $crate::__delegate_widget!(@unless $w dirty_flags {
            fn dirty_flags(&self) -> Option<&$crate::core::dirty::DirtyFlags> {
                self.$f.dirty_flags()
            }
        });
        $crate::__delegate_widget!(@unless_any $w [mark_dirty dirty_flags] {
            fn mark_dirty(&self, kinds: $crate::core::dirty::Dirty) {
                self.$f.mark_dirty(kinds)
            }
        });
        $crate::__delegate_widget!(@unless_any $w [retained_layout layout] {
            fn retained_layout(&self) -> bool {
                self.$f.retained_layout()
            }
        });
        $crate::__delegate_widget!(@unless_any $w [layout_clean layout] {
            fn layout_clean(&self) -> bool {
                self.$f.layout_clean()
            }
        });
        $crate::__delegate_widget!(@unless $w paints_self {
            fn paints_self(&self) -> bool {
                self.$f.paints_self()
            }
        });
        $crate::__delegate_widget!(@unless $w retains_paint {
            $crate::__delegate_widget!(@paints_own $w {
                fn retains_paint(&self) -> bool {
                    false
                }
            } {
                fn retains_paint(&self) -> bool {
                    self.$f.retains_paint()
                }
            });
        });
        $crate::__delegate_widget!(@unless $w renders_out_of_sight {
            fn renders_out_of_sight(&self) -> bool {
                self.$f.renders_out_of_sight()
            }
        });
        $crate::__delegate_widget!(@unless_any $w [
            paint_subtree_cacheable render render_text render_overlay render_overlay_text
            render_raised render_raised_text child_paint_offset clips_children
        ] {
            fn paint_subtree_cacheable(&self) -> bool {
                self.$f.paint_subtree_cacheable()
            }
        });
        $crate::__delegate_widget!(@unless_any $w [tick_idle tick] {
            fn tick_idle(&self) -> bool {
                self.$f.tick_idle()
            }
        });
        $crate::__delegate_widget!(@unless_any $w [
            ignores_position prepare_layout update_layout_boxes child_paint_offset
        ] {
            fn ignores_position(&self) -> bool {
                self.$f.ignores_position()
            }
        });
        $crate::__delegate_widget!(@unless_any $w [scroll_marks layout child_paint_offset] {
            fn scroll_marks(&self) -> Option<&$crate::core::dirty::ScrollMarks> {
                self.$f.scroll_marks()
            }
        });
        $crate::__delegate_widget!(@unless_any $w [requires_ordered_paint paint_effects] {
            fn requires_ordered_paint(&self) -> bool {
                self.$f.requires_ordered_paint()
            }
        });
        $crate::__delegate_widget!(@unless_any $w [visit_semantic_children semantic_children children] {
            fn visit_semantic_children<'a>(
                &'a self,
                visit: &mut dyn FnMut(&'a dyn $crate::core::widget::Widget) -> std::ops::ControlFlow<()>,
            ) {
                self.$f.visit_semantic_children(visit)
            }
        });
        $crate::__delegate_widget!(@unless $w child_paint_offset {
            fn child_paint_offset(&self) -> (f32, f32) {
                self.$f.child_paint_offset()
            }
        });
        $crate::__delegate_widget!(@unless $w clips_children {
            fn clips_children(&self) -> bool {
                self.$f.clips_children()
            }
        });
        $crate::__delegate_widget!(@unless $w paint_transform {
            fn paint_transform(
                &self,
                rect: $crate::layout::engine::LayoutRect,
            ) -> $crate::scene::Affine2 {
                self.$f.paint_transform(rect)
            }
        });
        $crate::__delegate_widget!(@unless $w paint_projection {
            fn paint_projection(
                &self,
                rect: $crate::layout::engine::LayoutRect,
            ) -> Option<$crate::scene::Projective2> {
                self.$f.paint_projection(rect)
            }
        });
        $crate::__delegate_widget!(@unless $w paint_opacity {
            fn paint_opacity(&self) -> f32 {
                self.$f.paint_opacity()
            }
        });
        $crate::__delegate_widget!(@unless $w paint_effects {
            fn paint_effects(&self) -> Option<&std::sync::Arc<$crate::scene::GroupEffects>> {
                self.$f.paint_effects()
            }
        });
        $crate::__delegate_widget!(@unless $w ordered_paint {
            #[allow(clippy::too_many_arguments)]
            fn ordered_paint(
                &self,
                rect: $crate::layout::engine::LayoutRect,
                clip: $crate::layout::engine::LayoutRect,
                theme: &$crate::core::theme::ThemeManager,
                primitives: &[$crate::scene::instance::GpuPrimitiveInstance],
                text: &[$crate::core::widget::TextDrawCommand],
                overlay: bool,
                out: &mut Vec<$crate::scene::PaintCommand>,
            ) {
                self.$f
                    .ordered_paint(rect, clip, theme, primitives, text, overlay, out)
            }
        });
        $crate::__delegate_widget!(@unless_any $w [
            visit_children visit_semantic_children semantic_children children
        ] {
            fn visit_children<'a>(
                &'a self,
                visit: &mut dyn FnMut(&'a dyn $crate::core::widget::Widget),
            ) {
                visit($crate::core::widget::AsWidget::as_widget(&self.$f))
            }
        });
        $crate::__delegate_widget!(@unless_any $w [visit_children_mut children_mut] {
            fn visit_children_mut<'a>(
                &'a mut self,
                visit: &mut dyn FnMut(&'a mut (dyn $crate::core::widget::Widget + 'static)),
            ) {
                visit($crate::core::widget::AsWidget::as_widget_mut(&mut self.$f))
            }
        });
        $crate::__delegate_widget!(@unless $w on_descendant_closed {
            fn on_descendant_closed(
                &mut self,
                notice: &$crate::core::close::CloseNotice,
            ) -> $crate::core::close::ClosePropagation {
                self.$f.on_descendant_closed(notice)
            }
        });
        $crate::__delegate_widget!(@unless $w is_close_boundary {
            fn is_close_boundary(&self) -> bool {
                self.$f.is_close_boundary()
            }
        });
        $crate::__delegate_widget!(@unless $w last_paint_transform {
            fn last_paint_transform(&self) -> Option<$crate::scene::Affine2> {
                self.$f.last_paint_transform()
            }
        });
        $crate::__delegate_widget!(@unless $w has_open_popup {
            fn has_open_popup(&self) -> bool {
                self.$f.has_open_popup()
            }
        });
        $crate::__delegate_widget!(@unless $w prepare_layout {
            fn prepare_layout(
                &mut self,
                boxes: &$crate::layout::engine::LayoutBoxes,
            ) -> bool {
                self.$f.prepare_layout(boxes)
            }
        });
        $crate::__delegate_widget!(@unless $w set_wakeup_notifier {
            fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
                self.$f.set_wakeup_notifier(wakeup)
            }
        });
        $crate::__delegate_widget!(@unless $w id {
            fn id(&self) -> $crate::core::widget::WidgetId {
                self.$f.id()
            }
        });
        $crate::__delegate_widget!(@unless $w layout {
            fn layout(
                &mut self,
                engine: &mut $crate::layout::engine::LayoutEngine,
                ctx: &$crate::css::values::CssContext,
            ) -> $crate::layout::NodeId {
                self.$f.laid_out(engine, ctx)
            }
        });
        $crate::__delegate_widget!(@unless $w render {
            fn render(
                &self,
                rect: $crate::layout::engine::LayoutRect,
                clip: $crate::layout::engine::LayoutRect,
                theme: &$crate::core::theme::ThemeManager,
                instances: &mut Vec<$crate::scene::instance::GpuPrimitiveInstance>,
            ) {
                self.$f.render(rect, clip, theme, instances)
            }
        });
        $crate::__delegate_widget!(@unless $w scoped_theme {
            fn scoped_theme(
                &self,
                inherited: &$crate::core::theme::ThemeManager,
            ) -> Option<std::rc::Rc<$crate::core::theme::ThemeManager>> {
                self.$f.scoped_theme(inherited)
            }
        });
        $crate::__delegate_widget!(@unless $w render_text {
            fn render_text(
                &self,
                rect: $crate::layout::engine::LayoutRect,
                clip: $crate::layout::engine::LayoutRect,
                theme: &$crate::core::theme::ThemeManager,
                text_commands: &mut Vec<$crate::core::widget::TextDrawCommand>,
            ) {
                self.$f.render_text(rect, clip, theme, text_commands)
            }
        });
        $crate::__delegate_widget!(@unless $w ime_caret_area {
            fn ime_caret_area(
                &self,
                rect: $crate::layout::engine::LayoutRect,
            ) -> Option<$crate::layout::engine::LayoutRect> {
                self.$f.ime_caret_area(rect)
            }
        });
        $crate::__delegate_widget!(@unless $w text_input_traits {
            fn text_input_traits(
                &self,
            ) -> Option<$crate::core::text_input::TextInputTraits> {
                self.$f.text_input_traits()
            }
        });
        $crate::__delegate_widget!(@unless $w cursor_at {
            fn cursor_at(
                &self,
                point: $crate::core::coords::LogicalPoint,
                rect: $crate::layout::engine::LayoutRect,
            ) -> Option<$crate::core::cursor::CursorIcon> {
                self.$f.cursor_at(point, rect)
            }
        });
        $crate::__delegate_widget!(@unless $w passes_unhandled_keys {
            fn passes_unhandled_keys(&self) -> bool {
                self.$f.passes_unhandled_keys()
            }
        });
        $crate::__delegate_widget!(@unless $w handle_event {
            fn handle_event(
                &mut self,
                event: &$crate::js::events::DomEvent,
                rect: $crate::layout::engine::LayoutRect,
            ) -> $crate::core::widget::EventResponse {
                self.$f.handle_event(event, rect)
            }
        });
        $crate::__delegate_widget!(@unless $w children {
            fn children(&self) -> &[Box<dyn $crate::core::widget::Widget>] {
                self.$f.children()
            }
        });
        $crate::__delegate_widget!(@unless_any $w [semantic_children children] {
            fn semantic_children(&self) -> Vec<&dyn $crate::core::widget::Widget> {
                self.$f.semantic_children()
            }
        });
        $crate::__delegate_widget!(@unless $w keyboard_focus_scope {
            fn keyboard_focus_scope(
                &self,
            ) -> Option<$crate::core::interaction::KeyboardFocusScope> {
                self.$f.keyboard_focus_scope()
            }
        });
        $crate::__delegate_widget!(@unless $w dismiss_active_modal {
            fn dismiss_active_modal(&mut self) -> bool {
                self.$f.dismiss_active_modal()
            }
        });
        $crate::__delegate_widget!(@unless $w predictive_back {
            fn predictive_back(&mut self, progress: Option<f32>) -> bool {
                self.$f.predictive_back(progress)
            }
        });
        $crate::__delegate_widget!(@unless $w request_keyboard_reveal {
            fn request_keyboard_reveal(&mut self, target: $crate::core::widget::WidgetId) -> bool {
                self.$f.request_keyboard_reveal(target)
            }
        });
        $crate::__delegate_widget!(@unless $w collect_scroll_focus_candidates {
            fn collect_scroll_focus_candidates(
                &self,
                hits: &[$crate::core::interaction::WidgetHitBox],
                boxes: &$crate::layout::engine::LayoutBoxes,
                out: &mut Vec<$crate::core::widget::WidgetId>,
            ) {
                self.$f.collect_scroll_focus_candidates(hits, boxes, out)
            }
        });
        $crate::__delegate_widget!(@unless $w collect_layout_diagnostics {
            fn collect_layout_diagnostics(
                &self,
                out: &mut Vec<(
                    $crate::core::widget::WidgetId,
                    $crate::layout::engine::LayoutStabilization,
                )>,
            ) {
                self.$f.collect_layout_diagnostics(out)
            }
        });
        $crate::__delegate_widget!(@unless $w handle_global_shortcut {
            fn handle_global_shortcut(
                &mut self,
                event: &$crate::js::events::DomEvent,
                boxes: &$crate::layout::engine::LayoutBoxes,
            ) -> $crate::core::widget::EventResponse {
                self.$f.handle_global_shortcut(event, boxes)
            }
        });
        $crate::__delegate_widget!(@unless $w children_mut {
            fn children_mut(&mut self) -> &mut [Box<dyn $crate::core::widget::Widget>] {
                self.$f.children_mut()
            }
        });
        $crate::__delegate_widget!(@unless $w is_hit_testable {
            fn is_hit_testable(&self) -> bool {
                self.$f.is_hit_testable()
            }
        });
        $crate::__delegate_widget!(@unless $w focus_ring {
            fn focus_ring(
                &self,
                rect: $crate::layout::engine::LayoutRect,
                theme: &$crate::core::theme::ThemeManager,
            ) -> $crate::core::widget::FocusRing {
                self.$f.focus_ring(rect, theme)
            }
        });
        $crate::__delegate_widget!(@unless $w focus_ring_of {
            fn focus_ring_of(
                &self,
                id: $crate::core::widget::WidgetId,
                rect: $crate::layout::engine::LayoutRect,
                theme: &$crate::core::theme::ThemeManager,
            ) -> Option<$crate::core::widget::FocusRing> {
                self.$f.focus_ring_of(id, rect, theme)
            }
        });
        $crate::__delegate_widget!(@unless $w is_focusable {
            fn is_focusable(&self) -> bool {
                self.$f.is_focusable()
            }
        });
        $crate::__delegate_widget!(@unless $w wants_tab {
            fn wants_tab(&self) -> bool {
                self.$f.wants_tab()
            }
        });
        $crate::__delegate_widget!(@unless $w autofocus_target {
            fn autofocus_target(&self) -> Option<$crate::core::widget::WidgetId> {
                self.$f.autofocus_target()
            }
        });
        $crate::__delegate_widget!(@unless $w visit_focus_parts {
            fn visit_focus_parts(&self, visit: &mut dyn FnMut($crate::core::widget::WidgetId)) {
                self.$f.visit_focus_parts(visit)
            }
        });
        $crate::__delegate_widget!(@unless $w z_layer {
            fn z_layer(&self) -> u32 {
                self.$f.z_layer()
            }
        });
        $crate::__delegate_widget!(@unless $w overlay_is_modal {
            fn overlay_is_modal(&self) -> bool {
                self.$f.overlay_is_modal()
            }
        });
        $crate::__delegate_widget!(@unless $w overlay_above_modals {
            fn overlay_above_modals(&self) -> bool {
                self.$f.overlay_above_modals()
            }
        });
        $crate::__delegate_widget!(@unless $w modal_stamp {
            fn modal_stamp(&self) -> u64 {
                self.$f.modal_stamp()
            }
        });
        $crate::__delegate_widget!(@unless_any $w [top_modal_stamp modal_stamp] {
            fn top_modal_stamp(&self) -> u64 {
                self.$f.top_modal_stamp()
            }
        });
        $crate::__delegate_widget!(@unless $w overlay_uses_window_viewport {
            fn overlay_uses_window_viewport(&self) -> bool {
                self.$f.overlay_uses_window_viewport()
            }
        });
        $crate::__delegate_widget!(@unless $w render_overlay {
            fn render_overlay(
                &self,
                rect: $crate::layout::engine::LayoutRect,
                clip: $crate::layout::engine::LayoutRect,
                theme: &$crate::core::theme::ThemeManager,
                instances: &mut Vec<$crate::scene::instance::GpuPrimitiveInstance>,
            ) {
                self.$f.render_overlay(rect, clip, theme, instances)
            }
        });
        $crate::__delegate_widget!(@unless $w render_overlay_text {
            fn render_overlay_text(
                &self,
                rect: $crate::layout::engine::LayoutRect,
                clip: $crate::layout::engine::LayoutRect,
                theme: &$crate::core::theme::ThemeManager,
                text_commands: &mut Vec<$crate::core::widget::TextDrawCommand>,
            ) {
                self.$f.render_overlay_text(rect, clip, theme, text_commands)
            }
        });
        $crate::__delegate_widget!(@unless $w is_stacking_context {
            fn is_stacking_context(&self) -> bool {
                self.$f.is_stacking_context()
            }
        });
        $crate::__delegate_widget!(@unless $w raised_materials {
            fn raised_materials(
                &self,
                rect: $crate::layout::engine::LayoutRect,
                clip: $crate::layout::engine::LayoutRect,
                theme: &$crate::core::theme::ThemeManager,
                out: &mut Vec<$crate::scene::PaintCommand>,
            ) {
                self.$f.raised_materials(rect, clip, theme, out)
            }
        });
        $crate::__delegate_widget!(@unless $w render_raised {
            fn render_raised(
                &self,
                rect: $crate::layout::engine::LayoutRect,
                clip: $crate::layout::engine::LayoutRect,
                theme: &$crate::core::theme::ThemeManager,
                instances: &mut Vec<$crate::scene::instance::GpuPrimitiveInstance>,
            ) {
                self.$f.render_raised(rect, clip, theme, instances)
            }
        });
        $crate::__delegate_widget!(@unless $w render_raised_text {
            fn render_raised_text(
                &self,
                rect: $crate::layout::engine::LayoutRect,
                clip: $crate::layout::engine::LayoutRect,
                theme: &$crate::core::theme::ThemeManager,
                text_commands: &mut Vec<$crate::core::widget::TextDrawCommand>,
            ) {
                self.$f.render_raised_text(rect, clip, theme, text_commands)
            }
        });
        $crate::__delegate_widget!(@unless $w on_child_event_handled {
            fn on_child_event_handled(&mut self, rect: $crate::layout::engine::LayoutRect) {
                self.$f.on_child_event_handled(rect)
            }
        });
        $crate::__delegate_widget!(@unless $w accessibility_node {
            fn accessibility_node(
                &self,
                rect: $crate::layout::engine::LayoutRect,
            ) -> Option<$crate::core::accessibility::AccessibleNode> {
                self.$f.accessibility_node(rect)
            }
        });
        $crate::__delegate_widget!(@unless $w virtual_accessibility_nodes {
            fn virtual_accessibility_nodes(
                &self,
                rect: $crate::layout::engine::LayoutRect,
            ) -> Vec<$crate::core::accessibility::AccessibleNode> {
                self.$f.virtual_accessibility_nodes(rect)
            }
        });
        $crate::__delegate_widget!(@unless_any $w [accessible_node accessibility_node] {
            fn accessible_node(
                &self,
                rect: $crate::layout::engine::LayoutRect,
            ) -> Option<$crate::core::accessibility::AccessibleNode> {
                self.$f.accessible_node(rect)
            }
        });
        $crate::__delegate_widget!(@unless $w update_layout_boxes {
            fn update_layout_boxes(
                &mut self,
                box_map: &$crate::layout::engine::LayoutBoxes,
            ) {
                self.$f.update_layout_boxes(box_map)
            }
        });
        $crate::__delegate_widget!(@unless $w active_capture_widget {
            fn active_capture_widget(&self) -> Option<$crate::core::widget::WidgetId> {
                self.$f.active_capture_widget()
            }
        });
        $crate::__delegate_widget!(@unless $w set_reduced_motion {
            fn set_reduced_motion(&mut self, reduced: bool) {
                self.$f.set_reduced_motion(reduced)
            }
        });
        $crate::__delegate_widget!(@unless $w tick {
            fn tick(&mut self, dt: f32) -> bool {
                self.$f.tick(dt)
            }
        });
        $crate::__delegate_widget!(@unless $w collect_overlay_hit_boxes {
            fn collect_overlay_hit_boxes(
                &self,
                rect: $crate::layout::engine::LayoutRect,
                clip: $crate::layout::engine::LayoutRect,
                hit_boxes: &mut Vec<$crate::core::interaction::WidgetHitBox>,
                box_map: &mut $crate::layout::engine::LayoutBoxes,
            ) {
                self.$f.collect_overlay_hit_boxes(rect, clip, hit_boxes, box_map)
            }
        });
        $crate::__delegate_widget!(@unless_any $w [dispatch_event_to_target handle_event] {
            fn dispatch_event_to_target(
                &mut self,
                target: $crate::core::widget::WidgetId,
                event: &$crate::js::events::DomEvent,
                rect: $crate::layout::engine::LayoutRect,
            ) -> $crate::core::widget::EventResponse {
                self.$f.dispatch_event_to_target(target, event, rect)
            }
        });
    };
}

#[cfg(test)]
mod tests {
    use crate::core::widget::{EventResponse, Widget, WidgetId};
    use crate::css::values::CssContext;
    use crate::js::events::{DomEvent, DomEventKind};
    use crate::layout::engine::{LayoutEngine, LayoutRect};
    use crate::layout::NodeId;
    use std::collections::BTreeSet;

    /// The methods of `pub trait Widget` (four-space `fn` lines of its block).
    fn trait_methods() -> BTreeSet<String> {
        let source = include_str!("mod.rs");
        let start = source.find("pub trait Widget:").unwrap_or_default();
        let block = source.get(start..).unwrap_or_default();
        let end = block.find("\n}\n").unwrap_or(block.len());
        let mut methods = names(block.get(..end).unwrap_or_default(), "    fn ");
        // Not a hook of a widget: it is `layout` as a parent calls it, the
        // same for every widget, and a wrapper's own `layout` forwards
        // through it.
        methods.remove("laid_out");
        methods
    }

    /// The names after `prefix` up to `(` or `<`, one per line that starts with it.
    fn names(text: &str, prefix: &str) -> BTreeSet<String> {
        text.lines()
            .filter_map(|line| line.strip_prefix(prefix))
            .map(|rest| {
                rest.chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect()
            })
            .collect()
    }

    /// A method added to `Widget` must be forwarded by
    /// `delegate_widget!`, or this fails: its forwarding list and its
    /// `@unless` arms both name every method of the trait.
    #[test]
    fn every_method_is_forwarded() {
        let methods = trait_methods();
        assert!(methods.len() > 50, "the trait was found: {methods:?}");
        let source = include_str!("delegate.rs");
        let forward = source
            .find("(@forward $f:ident $w:tt)")
            .and_then(|start| source.get(start..))
            .unwrap_or_default();
        let end = forward.find("\n    };\n}").unwrap_or(forward.len());
        let body: String = forward
            .get(..end)
            .unwrap_or_default()
            .lines()
            .map(|line| format!("{}\n", line.trim_start()))
            .collect();
        let forwarded = names(&body, "fn ");
        assert_eq!(
            forwarded, methods,
            "delegate_widget! forwards exactly the trait"
        );
        let arms: BTreeSet<String> = source
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("(@unless ["))
            .filter_map(|rest| rest.split_whitespace().next())
            .filter(|name| !name.starts_with('$') && *name != "]")
            .map(str::to_owned)
            .collect();
        assert_eq!(arms, methods, "an `@unless` arm per method");
    }

    #[derive(Debug)]
    struct Leaf {
        id: WidgetId,
        events: usize,
    }

    impl Widget for Leaf {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn layout(&mut self, engine: &mut LayoutEngine, _: &CssContext) -> NodeId {
            engine.fallback_leaf_node()
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &crate::core::theme::ThemeManager,
            _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
        ) {
        }
        fn handle_event(&mut self, _: &DomEvent, _: LayoutRect) -> EventResponse {
            self.events += 1;
            EventResponse::Handled
        }
        fn is_focusable(&self) -> bool {
            true
        }
        fn tick_idle(&self) -> bool {
            true
        }
    }

    #[derive(Debug)]
    struct Plain {
        inner: Leaf,
    }

    impl Widget for Plain {
        crate::delegate_widget!(inner);
    }

    #[derive(Debug)]
    struct Counting {
        inner: Box<dyn Widget>,
        seen: usize,
    }

    impl Widget for Counting {
        crate::delegate_widget! {
            inner;
            /// Sees the event first.
            fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
                self.seen += 1;
                self.inner.handle_event(event, rect)
            }
            fn tick(&mut self, dt: f32) -> bool {
                self.inner.tick(dt)
            }
            fn render_text(
                &self,
                _: LayoutRect,
                _: LayoutRect,
                _: &crate::core::theme::ThemeManager,
                _: &mut Vec<crate::core::widget::TextDrawCommand>,
            ) {
            }
        }
    }

    #[derive(Debug)]
    struct Field {
        id: WidgetId,
        traits: Option<crate::core::text_input::TextInputTraits>,
    }

    impl Widget for Field {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn layout(&mut self, engine: &mut LayoutEngine, _: &CssContext) -> NodeId {
            engine.fallback_leaf_node()
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &crate::core::theme::ThemeManager,
            _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
        ) {
        }
        fn ime_caret_area(&self, rect: LayoutRect) -> Option<LayoutRect> {
            Some(rect)
        }
        fn text_input_traits(&self) -> Option<crate::core::text_input::TextInputTraits> {
            self.traits
        }
    }

    #[derive(Debug)]
    struct Around {
        inner: Box<dyn Widget>,
    }

    impl Widget for Around {
        crate::delegate_widget!(inner);
    }

    #[test]
    fn text_input_traits_pass_through_a_wrapper() {
        use crate::core::text_input::{EnterAction, KeyboardKind, TextInputTraits};
        let traits = TextInputTraits::new()
            .with_keyboard(KeyboardKind::Email)
            .with_enter(EnterAction::Next);
        let wrapped = Around {
            inner: Box::new(Around {
                inner: Box::new(Field {
                    id: WidgetId(9),
                    traits: Some(traits),
                }),
            }),
        };
        assert_eq!(wrapped.text_input_traits(), Some(traits));
        let silent = Around {
            inner: Box::new(Field {
                id: WidgetId(10),
                traits: None,
            }),
        };
        assert_eq!(silent.text_input_traits(), None);
        assert_eq!(
            crate::core::host_bridge::text_input_traits_of(&silent, LayoutRect::default()),
            TextInputTraits::new(),
            "no traits and no password node: plain text"
        );
    }

    #[test]
    fn a_plain_wrapper_is_its_inner_widget() {
        let id = WidgetId(7);
        let plain = Plain {
            inner: Leaf { id, events: 0 },
        };
        assert_eq!(plain.id(), id);
        assert!(plain.is_focusable());
        assert!(plain.tick_idle());
        assert!(plain.retains_paint());
        let mut seen = Vec::new();
        plain.visit_children(&mut |child| seen.push(child.id()));
        assert_eq!(seen, vec![id], "finders see the inner widget itself");
    }

    #[test]
    fn written_methods_stop_what_depends_on_them() {
        let id = WidgetId(8);
        let mut wrapper = Counting {
            inner: Box::new(Leaf { id, events: 0 }),
            seen: 0,
        };
        let event = DomEvent::new(DomEventKind::Focus);
        let response = wrapper.dispatch_event_to_target(id, &event, LayoutRect::default());
        assert_eq!(response, EventResponse::Handled);
        assert_eq!(wrapper.seen, 1, "dispatch reaches the written handle_event");
        assert!(!wrapper.tick_idle(), "a written tick is never assumed idle");
        assert!(
            !wrapper.retains_paint(),
            "a written render_text is repainted"
        );
        assert!(wrapper.is_focusable(), "the rest is still forwarded");
    }
}
