use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::AccessibleTextLayout;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags};
use iron_engine_core::core::prop::Bind;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, Widget, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::edit::{key_commands, EditCommand, EditOutcome};
use iron_engine_core::text::layout::TextLayout;

use super::*;

impl Widget for Md3TextField {
    fn ignores_position(&self) -> bool {
        true
    }
    crate::autofocus!(widget field autofocus);
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        let cursor = self.cursor.resolve(self.disabled);
        // The trailing action (clear, show password, icon) is a button.
        if !self.disabled
            && self.trailing_visible()
            && self.trailing_rect(rect).contains_point(point.x, point.y)
        {
            return Some(iron_engine_core::core::cursor::CursorIcon::Default);
        }
        cursor
    }
    fn ime_caret_area(&self, rect: LayoutRect) -> Option<LayoutRect> {
        if !self.edits_text() {
            return None;
        }
        let (x, _) = self.caret_and_scroll(rect);
        Some(LayoutRect::new(x, rect.y, 2.0, rect.height))
    }
    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        self.text_input_traits_with(|traits| traits)
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // The outlined field paints its focused outline itself (the theme's
        // ring color and width) with the label's notch; a central ring on
        // the same edge would cross the floating label.
        if self.variant == TextFieldVariant::Outlined && !self.grouped {
            return iron_engine_core::core::widget::FocusRing::Own;
        }
        self.focus_ring_in(self.body_rect(rect), theme)
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.autofocus.on_layout(self.id, !self.disabled);
        // The springs of the theme (and of a `ThemeScope`).
        self.indicator.set_motion(&ctx.motion);
        self.float.set_motion(&ctx.motion);
        let painted = self.paint_key();
        if self.sync_props() {
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        self.adopt_rebuilt_focus();
        // The context's strings and metrics change what is painted
        // (labels of the trailing action, error text, sizes).
        let strings = ctx.strings();
        if !std::ptr::eq(self.strings, strings) || self.metrics != ctx.ui_metrics {
            self.marks.mark(Dirty::PAINT);
        }
        self.strings = strings;
        self.metrics = ctx.ui_metrics;
        self.validation.set_context(strings, &ctx.motion);
        // The direction mirrors what is painted (not the box).
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.marks.mark(Dirty::PAINT | Dirty::TEXT);
        }
        if self.disabled {
            self.is_focused = false;
            self.selecting = false;
            self.preedit_text = None;
        } else if self.is_readonly {
            self.preedit_text = None;
        }
        // What the steps above changed (a bind, an adopted focus, a
        // disabled field losing its focus) is a repaint.
        if self.paint_key() != painted {
            self.marks.mark(Dirty::PAINT);
        }
        self.sync_state_style(ctx);
        self.sync_motion();
        let metrics = self.metrics;
        // The key covers everything the closure captures (the metrics are
        // tracked by the engine), so an unchanged field keeps its node clean.
        // The same key and the style decide whether the node of the
        // last pass is reused as it is.
        let key = self.layout_key();
        let style = self.container_flex_style();
        if let Some(node) = self.marks.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let label_inside = self.label_inside();
        let label_slot = self.label_slot();
        let grouped = self.grouped;
        let inline = self.inline;
        let support = self.support_text().map(str::to_owned);
        let counter = self.max_length.map(|max| format!("{max}/{max}"));
        let node = engine
            .create_keyed_height_node(&style, ctx, key, || {
                move |width| {
                    // The label is one line: its slot never grows.
                    // Inside a group the group lays out the support row.
                    let support = if grouped {
                        0.0
                    } else {
                        support_row_height(metrics, support.as_deref(), counter.as_deref(), width)
                    };
                    let body = if inline {
                        metrics.text_height(INLINE_LINE_HEIGHT)
                    } else {
                        field_body_height(metrics, label_inside)
                    };
                    label_slot + body + support
                }
            })
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.marks.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if self.is_focused {
            remember_caret(
                self.id,
                self.cursor_pos,
                self.selection_anchor,
                self.preedit_text.as_deref(),
            );
        }
        let s = theme.scheme();
        let body = self.body_rect(rect);
        // The focused outline follows the theme's focus ring (2 dp,
        // 3 dp and opaque under high contrast). Inside a group the group
        // paints the shared shape.
        if !self.grouped {
            let notch = self.outline_notch(rect);
            self.paint_shape(body, notch, clip, theme, instances);
        }
        // Boxes behind the search matches of the label and support text.
        self.push_search_boxes(rect, clip, theme, instances);

        // Typing caret when focused
        if self.is_focused && !self.disabled {
            let center = self.input_center(rect);
            // The value line measured once for this paint.
            let line = self.value_line(rect);
            let content_clip = self.line_clip(&line, center, clip).to_array();
            let range = self.selected_range();
            if !range.is_empty() {
                self.with_display_value(|value| {
                    let layout = TextLayout::shape(value, self.input_style().size);
                    for (start, width) in layout.selection_spans(value, range) {
                        instances.push(GpuPrimitiveInstance {
                            bounds: [
                                line.text_x + start - line.scroll + line.shift,
                                center - self.metrics.text_height(24.0) * 0.5,
                                width,
                                self.metrics.text_height(24.0),
                            ],
                            clip_bounds: content_clip,
                            bg_color: s.primary.with_alpha(45).to_linear_f32_rgba(),
                            ..Default::default()
                        });
                    }
                });
            }
            let cursor_x = line.caret_x;
            let cursor_y = center - self.metrics.text_height(20.0) * 0.5;
            // The blink hides the caret in its off phase.
            if self.blink.visible() {
                instances.push(GpuPrimitiveInstance {
                    bounds: [cursor_x, cursor_y, 2.0, self.metrics.text_height(20.0)],
                    clip_bounds: content_clip,
                    corner_radii: [1.0, 1.0, 1.0, 1.0], // geometry: caret
                    bg_color: s.primary.to_linear_f32_rgba(),
                    state_color: [0.0; 4],
                    border_color: [0.0; 4],
                    ripple_data: [0.0; 4],
                    shadow_data: [0.0; 4],
                    shadow_key: [0.0; 4],
                    notch_data: [0.0; 4],
                });
            }

            // Underline of the IME composition text, when active (under the
            // composition, wherever its caret is).
            if let Some(composed) = &line.composed {
                let start = line.origin() + composed.preedit_x.start;
                instances.push(GpuPrimitiveInstance {
                    bounds: [
                        start,
                        cursor_y + self.metrics.text_height(20.0) - 1.0,
                        (composed.preedit_x.end - composed.preedit_x.start).max(8.0),
                        1.5,
                    ],
                    clip_bounds: content_clip,
                    corner_radii: [0.0; 4],
                    bg_color: s.secondary.to_linear_f32_rgba(),
                    state_color: [0.0; 4],
                    border_color: [0.0; 4],
                    ripple_data: [0.0; 4],
                    shadow_data: [0.0; 4],
                    shadow_key: [0.0; 4],
                    notch_data: [0.0; 4],
                });
            }
        }
        // The spinner of an asynchronous validator that waits.
        if self.validation.is_validating() {
            let slot = crate::widget_kit::field_validation::spinner_slot(self.spinner_area(rect));
            self.validation
                .paint(slot, s.primary, clip.intersect(rect), instances);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        self.paint_body_text(rect, clip, theme, text_commands);
        // Supporting or error text and counter (in a group, the group paints them).
        if !self.grouped {
            let body = self.body_rect(rect);
            self.paint_support(rect, body.y + body.height, clip, theme, text_commands);
        }
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.value_bind.as_ref(), &wake);
        Bind::wake(self.disabled_bind.as_ref(), &wake);
        self.status.set_wake(&wake);
        self.validation.set_wake(&wake);
        self.hooks.wake = Some(wake);
        self.marks.flags().mark(Dirty::TICK);
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.blink.set_reduced_motion(reduced);
        self.indicator.set_reduced_motion(reduced);
        self.float.set_reduced_motion(reduced);
        self.fade.set_reduced_motion(reduced);
        self.validation.set_reduced_motion(reduced);
        // Stopping the blink lights the caret.
        self.marks.mark(Dirty::PAINT);
    }

    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.marks.flags())
    }

    /// Retained layout. Every setter, event and bind marks.
    fn retained_layout(&self) -> bool {
        true
    }

    /// The marks alone. The fields are private and every setter
    /// marks, so the layout and paint keys are no longer recomputed on each
    /// query (the containers ask every child after any mark).
    fn layout_clean(&self) -> bool {
        self.marks.is_clean()
    }

    /// Idle unless the caret blink timer is armed (only
    /// while focused under a host), a spring moves or a reactive source
    /// is bound (its `tick` applies it). Every transition out of idle marks
    /// [`Dirty::TICK`] (`note_tick_state`).
    fn tick_idle(&self) -> bool {
        self.tick_idle_state()
    }

    fn tick(&mut self, dt: f32) -> bool {
        let blinked = if self.is_focused && !self.disabled {
            self.blink.tick(self.hooks.wake.as_ref())
        } else {
            self.blink.stop();
            false
        };
        let props = self.sync_props();
        // The asynchronous validator: its delay, its answer and a submit
        // held for it.
        let polled = self.poll_validation();
        if polled.submit {
            if let Some(callback) = &self.hooks.on_submit {
                callback(&self.value);
            }
        }
        let validating = self.validation.tick_spinner(dt);
        if validating {
            self.marks.mark(Dirty::PAINT);
        }
        self.sync_motion();
        let moving = self.indicator.tick(dt) | self.float.tick(dt);
        let live = self.fade.is_styled().then(|| self.interaction_state());
        let fading = self.fade.tick(|| live.unwrap_or_default(), dt);
        if fading {
            self.marks.mark(Dirty::PAINT);
        }
        props || blinked || moving || fading || polled.changed || polled.waiting || validating
    }

    /// The closure keeps every early `return` of the editing code; after it
    /// the text is published to a bound writable source.
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let (laid, painted) = (self.layout_key(), self.paint_key());
        // The hover is read only by the style of the hovered state.
        match event.kind {
            DomEventKind::PointerMove { .. } => {
                self.hovered =
                    !self.disabled && rect.contains_point(event.client_x, event.client_y);
            }
            DomEventKind::PointerLeave | DomEventKind::PointerCancel => self.hovered = false,
            _ => {}
        }
        let response = (|| -> EventResponse {
            if self.disabled {
                self.is_focused = false;
                self.selecting = false;
                self.preedit_text = None;
                return EventResponse::Ignored;
            }
            if self.is_readonly
                && (matches!(
                    event.kind,
                    DomEventKind::TextInput(_)
                        | DomEventKind::ImePreedit(..)
                        | DomEventKind::AccessibilitySetValue(_)
                        | DomEventKind::KeyDown {
                            key_code: vk::Backspace | vk::Delete,
                            ..
                        }
                ) || matches!(
                    event.kind,
                    DomEventKind::KeyDown {
                        key_code: vk::Y | vk::Z,
                        ctrl: true,
                        ..
                    }
                ))
            {
                self.preedit_text = None;
                return EventResponse::Ignored;
            }
            match &event.kind {
                // Assistive technology activates the trailing action.
                DomEventKind::AccessibilityItem { target, activate } => {
                    if *target == self.trailing_id && *activate && self.activate_trailing() {
                        EventResponse::Consumed
                    } else {
                        EventResponse::Ignored
                    }
                }
                DomEventKind::Click | DomEventKind::PointerDown { .. }
                    if self.trailing_visible()
                        && self
                            .trailing_rect(rect)
                            .contains_point(event.client_x, event.client_y) =>
                {
                    // The trailing action takes the click (and the
                    // field the focus) without moving the caret.
                    self.suppress_selection_click = false;
                    self.selecting = false;
                    if !self.is_focused {
                        self.is_focused = true;
                        self.blink.restart(self.hooks.wake.as_ref());
                    }
                    if matches!(event.kind, DomEventKind::Click) {
                        self.activate_trailing();
                    }
                    EventResponse::Consumed
                }
                DomEventKind::Click if self.suppress_selection_click => {
                    self.suppress_selection_click = false;
                    EventResponse::Consumed
                }
                DomEventKind::AccessibilitySetValue(value) => {
                    if value.contains(['\n', '\r']) {
                        return EventResponse::Ignored;
                    }
                    self.preedit_text = None;
                    if self.run(EditCommand::SetText(value.clone())).text_changed() {
                        self.notify_change();
                    }
                    self.validate_value(
                        crate::widget_kit::field_validation::ValidationTrigger::Edit,
                    );
                    EventResponse::Consumed
                }
                DomEventKind::AccessibilitySetSelection { anchor, focus } => {
                    match self.run(EditCommand::SetSelection {
                        anchor: *anchor,
                        focus: *focus,
                    }) {
                        EditOutcome::Ignored => EventResponse::Ignored,
                        _ => {
                            // An explicit selection keeps its anchor even when empty.
                            self.selection_anchor = Some(*anchor);
                            EventResponse::Consumed
                        }
                    }
                }
                DomEventKind::Click | DomEventKind::PointerDown { .. } => {
                    let inside = rect.contains_point(event.client_x, event.client_y);
                    let was_focused = self.is_focused;
                    self.is_focused = inside;
                    if was_focused && !inside {
                        self.blink.stop();
                        if let Some(callback) = &self.hooks.on_blur {
                            callback();
                        }
                    }
                    if inside {
                        self.blink.restart(self.hooks.wake.as_ref());
                        self.suppress_selection_click = false;
                        self.cursor_pos = self.caret_at_pointer(rect, event.client_x);
                        self.selection_anchor = Some(self.cursor_pos);
                        self.selecting = matches!(event.kind, DomEventKind::PointerDown { .. });
                        EventResponse::Consumed
                    } else {
                        EventResponse::Ignored
                    }
                }
                DomEventKind::PointerMove { x, .. } if self.selecting => {
                    self.cursor_pos = self.caret_at_pointer(rect, *x);
                    EventResponse::Consumed
                }
                DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel if self.selecting => {
                    self.suppress_selection_click = !self.selected_range().is_empty();
                    self.selecting = false;
                    EventResponse::Consumed
                }
                DomEventKind::Focus => {
                    self.is_focused = true;
                    self.blink.restart(self.hooks.wake.as_ref());
                    EventResponse::Consumed
                }
                DomEventKind::Blur => {
                    let was_focused = self.is_focused;
                    self.is_focused = false;
                    self.selecting = false;
                    self.preedit_text = None;
                    self.blink.stop();
                    if was_focused {
                        // Leaving a required field checks that it was filled
                        // in; leaving a field with validators runs them.
                        if self.is_required() || self.validation.is_set() {
                            let was_invalid = self.validation_error().is_some();
                            self.validate_value(
                                crate::widget_kit::field_validation::ValidationTrigger::Blur,
                            );
                            crate::widget_kit::feedback::validated(
                                was_invalid,
                                self.validation_error().is_some(),
                            );
                        }
                        if let Some(callback) = &self.hooks.on_blur {
                            callback();
                        }
                    }
                    EventResponse::Consumed
                }
                DomEventKind::ImePreedit(text, cursor) => {
                    if self.is_focused {
                        self.preedit_text = if text.is_empty() {
                            None
                        } else {
                            Some(text.clone())
                        };
                        self.preedit_cursor = cursor.map(|(_, end)| end);
                        EventResponse::Consumed
                    } else {
                        EventResponse::Ignored
                    }
                }
                DomEventKind::TextInput(text) => {
                    if self.is_focused {
                        self.preedit_text = None;
                        let outcome = self.run(EditCommand::Insert(text.clone()));
                        if outcome.text_changed() {
                            self.revalidate();
                            self.notify_change();
                        } else if outcome == EditOutcome::Rejected && self.is_full() {
                            // Typing into a field already at its maximum length.
                            crate::widget_kit::feedback::limit();
                        }
                        EventResponse::Consumed
                    } else {
                        EventResponse::Ignored
                    }
                }
                DomEventKind::KeyDown {
                    key_code,
                    ctrl,
                    shift: _,
                    alt,
                    ..
                } => {
                    if self.is_focused {
                        if *ctrl && !*alt && matches!(*key_code, vk::C | vk::V | vk::X) {
                            return self.clipboard_shortcut(*key_code);
                        }
                        if *key_code == crate::widget_kit::expressive_support::KEY_ESCAPE {
                            // Focus belongs to the InteractionManager. Escape
                            // cancels an IME composition; otherwise it bubbles
                            // (closing a modal or menu, for example).
                            // Escape never deletes the text, also with a
                            // Clear action (it used to, and a modal around
                            // the field could not close while it held text).
                            return if self.preedit_text.take().is_some() {
                                EventResponse::Consumed
                            } else {
                                EventResponse::Ignored
                            };
                        }
                        // The default bindings of the editing core.
                        let mut commands = key_commands(event, false, 1);
                        let last = commands.pop();
                        // Preparatory motions (Ctrl+K, Cmd+Backspace on macOS).
                        for prep in commands {
                            self.run(prep);
                        }
                        match last {
                            Some(EditCommand::Submit) => {
                                let was_invalid = self.validation_error().is_some();
                                self.revalidate_on(
                                    crate::widget_kit::field_validation::ValidationTrigger::Submit,
                                );
                                crate::widget_kit::feedback::validated(
                                    was_invalid,
                                    self.validation_error().is_some(),
                                );
                                // A submit while an asynchronous validator
                                // waits goes on with its answer (see `tick`).
                                if self.validation.is_validating() {
                                    self.validation.hold_submit();
                                } else if let Some(callback) = &self.hooks.on_submit {
                                    callback(&self.value);
                                }
                                EventResponse::Consumed
                            }
                            Some(
                                command @ (EditCommand::Backspace
                                | EditCommand::Delete
                                | EditCommand::DeleteWordBack
                                | EditCommand::DeleteWordForward),
                            ) => {
                                let had_selection = !self.selected_range().is_empty();
                                // A focused field never lets Backspace or
                                // Delete leak to app shortcuts, even at the edges.
                                if self.run(command).text_changed() {
                                    if had_selection {
                                        self.validate_value(
                                            crate::widget_kit::field_validation::ValidationTrigger::Edit,
                                        );
                                    } else {
                                        self.revalidate();
                                    }
                                    self.notify_change();
                                }
                                EventResponse::Consumed
                            }
                            Some(command @ (EditCommand::Undo | EditCommand::Redo)) => {
                                if self.run(command).text_changed() {
                                    self.revalidate();
                                    self.notify_change();
                                    EventResponse::Consumed
                                } else {
                                    EventResponse::Ignored
                                }
                            }
                            Some(command) => {
                                self.run(command);
                                EventResponse::Consumed
                            }
                            // A key that types is text, not a shortcut: the TextInput
                            // that follows inserts it, so keep it from the root
                            // (also the numeric keypad and punctuation).
                            None if !*ctrl
                                && !*alt
                                && iron_engine_core::core::keyboard::vk_types_text(*key_code) =>
                            {
                                EventResponse::Consumed
                            }
                            None => EventResponse::Ignored,
                        }
                    } else {
                        EventResponse::Ignored
                    }
                }
                _ => EventResponse::Ignored,
            }
        })();
        // A rebuild may come before the next paint (the app rebuilds
        // in layout after on_change); the recreated field adopts this caret.
        if self.is_focused {
            remember_caret(
                self.id,
                self.cursor_pos,
                self.selection_anchor,
                self.preedit_text.as_deref(),
            );
        }
        self.publish_value();
        self.sync_motion();
        self.note_tick_state();
        // Retained layout and paint see every change the event made,
        // also the ones that answer `Ignored` (a press outside blurs).
        self.mark_changes((laid, painted));
        self.interaction
            .observe(event, self.interaction_snapshot(), false, None);
        response
    }

    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        let mut node = iron_engine_core::core::accessibility::AccessibleNode::new(
            self.id,
            iron_engine_core::core::accessibility::AccessibilityRole::TextField,
            rect,
        )
        .with_label(self.label.clone())
        .with_password(self.is_password)
        .with_value(if self.is_password {
            "•".repeat(iron_engine_core::text::grapheme_count(&self.value))
        } else {
            self.value.clone()
        })
        .with_focusable(!self.disabled)
        .with_disabled(self.disabled)
        .with_focused(self.is_focused && !self.disabled);
        // Required, invalid and the error or supporting text; busy while an
        // asynchronous validator waits.
        node = self.validation.annotate(self.status.annotate(node));
        let count = iron_engine_core::text::grapheme_count(&self.value);
        node.text = Some(iron_engine_core::core::accessibility::AccessibleText {
            run: self.text_run,
            value: node.value.clone().unwrap_or_default(),
            anchor: self.selection_anchor.unwrap_or(self.cursor_pos).min(count),
            focus: self.cursor_pos.min(count),
            readonly: self.is_readonly || self.disabled,
            line_runs: Vec::new(),
            geometry: vec![],
            anchor_affinity: Default::default(),
            focus_affinity: self.cursor_affinity,
        });
        if let Some(text) = &mut node.text {
            let line = self.value_line(rect);
            let body = self.body_rect(rect);
            text.layout_geometry(
                &[LayoutRect::new(
                    line.origin(),
                    self.input_center(rect) - self.metrics.text_height(24.0) * 0.5,
                    body.width,
                    self.metrics.text_height(24.0),
                )],
                self.input_style().size,
                &self.text_fragment_ids,
            );
        }
        Some(node)
    }

    /// The trailing action is a virtual button child of the field.
    fn virtual_accessibility_nodes(
        &self,
        rect: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        if !self.trailing_visible() {
            return Vec::new();
        }
        let mut node = iron_engine_core::core::accessibility::AccessibleNode::new(
            self.trailing_id,
            iron_engine_core::core::accessibility::AccessibilityRole::Button,
            self.trailing_rect(rect),
        )
        .with_label(self.trailing_label().unwrap_or_default())
        .with_disabled(self.disabled);
        if self.trailing_action == Some(TrailingAction::ShowPassword) {
            node = node.with_toggled(self.show_password);
        }
        vec![node]
    }
}

impl Drop for Md3TextField {
    /// Sensitive and password fields leave no text behind in memory
    /// (the final buffer is zeroed; see the security notes for older buffers).
    /// The editing core's copy of the text is zeroed too.
    fn drop(&mut self) {
        if self.is_secret() {
            zeroize_string(&mut self.value);
            if let Some(preedit) = &mut self.preedit_text {
                zeroize_string(preedit);
            }
            self.edit.zeroize();
        }
    }
}
