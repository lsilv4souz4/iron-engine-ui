//! Implementation of the `Md3SearchBar` widget.

use super::*;
use iron_engine_core::layout::engine::LayoutBoxes;

impl Widget for Md3SearchBar {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn requires_ordered_paint(&self) -> bool {
        self.visible()
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.reveal.set_motion(&ctx.motion);
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        if self.list.name != self.strings.suggestions_list {
            self.list.name = self.strings.suggestions_list.to_owned();
            self.list.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
        }
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        let state = self.interaction_state();
        if self
            .fade
            .sync(StyleSlot::SearchBar, &self.style, ctx, || state)
        {
            self.marks.mark(Dirty::PAINT);
        }
        self.viewport.set(LayoutRect::new(
            0.0,
            0.0,
            ctx.viewport_width,
            ctx.viewport_height,
        ));
        let height = self.bar_height();
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(height));
        // Never wider than its parent: on a phone the trailing action would
        // be out of reach.
        style.min_width = CssValue::min_of(vec![
            CssValue::Dp(self.sizes().bar_min_width),
            CssValue::Percent(100.0),
        ]);
        self.effective_max_width().apply(&mut style);
        style.min_height = CssValue::Dp(height);
        style.flex_shrink = 0.0;
        // The bar and the suggestions list laid out last time are
        // reused while both are clean (the sizes come from the metrics, in
        // the context the record compares).
        if self.list.layout_clean() {
            if let Some(node) = self.marks.recall(engine, ctx, &style, 0) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.list.laid_out(engine, ctx);
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.marks.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.anchor.set(rect);
        if !self.expanded {
            self.draw(rect, rect, false, clip, theme, out);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.expanded {
            self.draw_text(rect, false, clip, theme, out);
        }
    }

    fn overlay_uses_window_viewport(&self) -> bool {
        true
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.anchor.set(rect);
        self.viewport.set(clip);
        if !self.visible() {
            return;
        }
        let view = self.view_rect(rect, clip);
        let header = self.header_rect(view);
        self.draw(header, view, true, clip, theme, out);
        let area = self.list_area(rect, clip);
        if self.suggestions > 0 && !area.is_empty() {
            self.list
                .render(self.list_rect(rect, clip), area.intersect(clip), theme, out);
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.visible() {
            return;
        }
        let view = self.view_rect(rect, clip);
        let header = self.header_rect(view);
        self.draw_text(header, true, clip, theme, out);
        let area = self.list_area(rect, clip);
        if self.suggestions > 0 && !area.is_empty() {
            self.list
                .render_text(self.list_rect(rect, clip), area.intersect(clip), theme, out);
        }
    }

    fn ordered_paint(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        _: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        if overlay && self.visible() {
            let mut commands = Vec::new();
            iron_engine_core::scene::paint::append_paint(&mut commands, primitives, text);
            out.push(iron_engine_core::scene::paint::PaintCommand::Transform {
                matrix: Affine2::IDENTITY,
                clip,
                opacity: self.reveal.value(),
                commands,
            });
        } else {
            iron_engine_core::scene::paint::append_paint(out, primitives, text);
        }
    }

    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        _: &mut LayoutBoxes,
    ) {
        self.anchor.set(rect);
        self.viewport.set(clip);
        if self.expanded {
            hits.push(WidgetHitBox {
                geometry: None,
                id: self.id,
                rect: clip,
                clip,
                z_layer: 10,
                is_focusable: true,
            });
        }
    }

    fn has_open_popup(&self) -> bool {
        self.expanded
    }

    fn keyboard_focus_scope(&self) -> Option<KeyboardFocusScope> {
        self.expanded.then(|| KeyboardFocusScope {
            owner: self.id,
            members: vec![self.id],
        })
    }

    fn dismiss_active_modal(&mut self) -> bool {
        if self.expanded {
            self.collapse_by_user();
            true
        } else {
            false
        }
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // Open, the view is painted as an overlay over the window
        // (its hit box is the viewport) while `rect` is still the collapsed
        // bar's box; a ring there is a stray rectangle on the view. The open
        // view shows its focus by its caret and the lit suggestion.
        if self.expanded {
            return iron_engine_core::core::widget::FocusRing::Own;
        }
        // Collapsed: the pill, as `draw` paints it.
        iron_engine_core::core::widget::FocusRing::role(
            theme,
            rect,
            md3_design::tokens::CornerRole::Full,
            md3_design::shape::CornerSides::All,
        )
    }

    fn cursor_at(
        &self,
        _point: iron_engine_core::core::coords::LogicalPoint,
        _rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        (!self.disabled).then_some(iron_engine_core::core::cursor::CursorIcon::Text)
    }

    fn ime_caret_area(&self, rect: LayoutRect) -> Option<LayoutRect> {
        if self.disabled || !self.expanded || !self.focused {
            return None;
        }
        let anchor = if self.anchor.get().width > 0.0 {
            self.anchor.get()
        } else {
            rect
        };
        Some(self.caret_rect(anchor, self.viewport.get()))
    }

    /// The search keyboard, with Enter labelled as search.
    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        use iron_engine_core::core::text_input::{EnterAction, KeyboardKind, TextInputTraits};
        if self.disabled || !self.expanded || !self.focused {
            return None;
        }
        Some(
            self.input_traits.apply(
                TextInputTraits::new()
                    .with_keyboard(KeyboardKind::Search)
                    .with_enter(EnterAction::Search),
            ),
        )
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let (open, painted) = (self.expanded, self.paint_key());
        let response = self.handle_event_inner(event, rect);
        if !self.caret_shown() {
            self.blink.stop();
        }
        self.note_tick_state();
        // Retained layout and paint see every change the event made.
        // Open, the view paints the suggestions list, whose own marks (a
        // hover, a press) do not reach the paint: the bar repaints on every
        // event the view gets.
        if open || self.expanded || self.paint_key() != painted {
            self.marks.mark(Dirty::PAINT);
        }
        response
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reveal.set_reduced_motion(reduced);
        self.reveal
            .set_target(if self.expanded { 1.0 } else { 0.0 });
        self.blink.set_reduced_motion(reduced);
        self.fade.set_reduced_motion(reduced);
        self.note_tick_state();
    }

    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.wake_binding.bind(&self.signal, wakeup.clone());
        Bind::wake(self.value_bind.as_ref(), &wakeup);
        self.wake = Some(wakeup);
        self.marks.flags().mark(Dirty::TICK);
    }

    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.marks.flags())
    }

    /// Retained layout. The bar's size comes from the context; the
    /// suggestions list it lays out is checked too. Every event, setter and
    /// bind marks.
    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.marks.is_clean()
            && self.list.layout_clean()
            && !self.value_bind.as_ref().is_some_and(Bind::has_pending)
    }

    /// Idle except for an armed caret (focus in the open field under a
    /// host), a reveal in motion or a pending open/close; every
    /// exit from idle marks [`Dirty::TICK`].
    fn tick_idle(&self) -> bool {
        self.tick_idle_state()
    }

    fn tick(&mut self, dt: f32) -> bool {
        let synced = match self.value_bind.as_ref().and_then(Bind::take) {
            Some(text) if text.as_str() != self.query() => {
                self.set_query(text);
                true
            }
            _ => false,
        };
        let blinked = if self.caret_shown() {
            self.blink.tick(self.wake.as_ref())
        } else {
            self.blink.stop();
            false
        };
        self.reveal
            .set_target(if self.expanded { 1.0 } else { 0.0 });
        let moving = self.reveal.tick(dt);
        let changed = self.expanded != self.was_expanded;
        self.was_expanded = self.expanded;
        let live = self.fade.is_styled().then(|| self.interaction_state());
        let fading = self.fade.tick(|| live.unwrap_or_default(), dt);
        if fading {
            self.marks.mark(Dirty::PAINT);
        }
        moving | changed | blinked | synced | fading
    }
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let bounds = if self.expanded {
            self.view_rect(
                if self.anchor.get().width > 0.0 {
                    self.anchor.get()
                } else {
                    rect
                },
                self.viewport.get(),
            )
        } else {
            rect
        };
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::ComboBox, bounds)
            .with_label(self.placeholder.clone())
            .with_value(self.query().to_owned())
            .with_expanded(self.expanded)
            .with_focusable(!self.disabled)
            .with_focused(self.focused && !self.disabled)
            .with_disabled(self.disabled);
        if self.in_list {
            node.active_descendant = self.list.item_ids().get(self.list.focus_index()).copied();
        }
        if self.expanded && self.suggestions > 0 {
            // The combobox controls its list of suggestions (`aria-controls`).
            node.controls = vec![self.list.id];
        }
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let anchor = if self.anchor.get().width > 0.0 && self.expanded {
            self.anchor.get()
        } else {
            rect
        };
        let viewport = self.viewport.get();
        let view = if self.expanded {
            self.view_rect(anchor, viewport)
        } else {
            rect
        };
        let header = if self.expanded {
            self.header_rect(view)
        } else {
            rect
        };
        let mut nodes = Vec::new();
        if self.expanded && self.variant == SearchViewVariant::FullScreen {
            nodes.push(
                AccessibleNode::new(
                    self.back_id,
                    AccessibilityRole::Button,
                    self.leading_rect(header),
                )
                .with_label(self.strings.back)
                .with_focusable(true),
            );
        }
        for (part, r) in self.trailing(header, self.expanded) {
            match part {
                Part::Action(i) => {
                    if let (Some(&action_id), Some(action)) =
                        (self.action_ids.get(i), self.actions.get(i))
                    {
                        nodes.push(
                            AccessibleNode::new(action_id, AccessibilityRole::Button, r)
                                .with_label(action.label.clone())
                                .with_focusable(!self.disabled)
                                .with_disabled(self.disabled),
                        );
                    }
                }
                Part::Clear => nodes.push(
                    AccessibleNode::new(self.clear_id, AccessibilityRole::Button, r)
                        .with_label(self.strings.clear)
                        .with_focusable(true),
                ),
                _ => {}
            }
        }
        if self.expanded && self.suggestions > 0 {
            let area = self.list_area(anchor, viewport);
            let list_rect = self.list_rect(anchor, viewport);
            // The list's own node holds its suggestions (the APG combobox
            // and listbox); the keyboard focus and the active descendant
            // stay on the combobox.
            if let Some(mut list) = self.list.accessibility_node(list_rect) {
                list.bounds = list.bounds.intersect(area);
                list.is_focusable = false;
                list.is_focused = false;
                list.active_descendant = None;
                nodes.push(list);
            }
            for mut n in self.list.virtual_accessibility_nodes(list_rect) {
                n.bounds = n.bounds.intersect(area);
                nodes.push(n.with_virtual_parent(self.list.id));
            }
        }
        nodes
    }
}
