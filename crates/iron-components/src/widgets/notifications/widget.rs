//! Implementation of the `Md3ToastHost` widget.

use super::*;
use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};

impl Widget for Md3ToastHost {
    fn focus_ring_of(
        &self,
        id: WidgetId,
        rect: LayoutRect,
        theme: &ThemeManager,
    ) -> Option<iron_engine_core::core::widget::FocusRing> {
        self.views.iter().any(|v| v.toast_id == id).then(|| {
            iron_engine_core::core::widget::FocusRing::slot(
                theme,
                rect,
                md3_design::app_style::StyleSlot::Toast,
            )
        })
    }

    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.clean(&self.content)
    }
    /// Idle with no controller change to read and every toast at rest: none
    /// entering, leaving or moving, and no deadline polled on the clock (a
    /// timer armed on the host wakes it through the controller's revision).
    /// It was idle only with no toast on screen.
    fn tick_idle(&self) -> bool {
        self.controller.revision() == self.seen_revision
            && self
                .views
                .iter()
                .all(|v| !v.leaving && !v.enter.is_active() && !v.offset.is_active())
            && (self.views.is_empty() || !self.controller.is_polling())
            && self.retained.idle(&self.content)
    }

    /// The host draws nothing in its own layer: the toasts are
    /// painted by the overlay (never retained), and the rectangle the stack
    /// is laid out in is taken in `update_layout_boxes`.
    fn paints_self(&self) -> bool {
        false
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    /// The toasts take the focus under ids of their own: a focus trap
    /// around the host holds them.
    fn visit_focus_parts(&self, visit: &mut dyn FnMut(WidgetId)) {
        for v in self.views.iter().filter(|v| !v.leaving) {
            visit(v.toast_id);
        }
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.content
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.content
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        *self
            .wake_slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(wake.clone());
        for child in &mut self.content {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.strings = ctx.strings();
        // The springs of the theme (and of a `ThemeScope`).
        if self.motion != ctx.motion {
            self.motion = ctx.motion;
            for v in &mut self.views {
                v.enter.set_motion(&ctx.motion);
                v.offset.set_motion(&ctx.motion);
            }
        }
        if self.metrics != ctx.ui_metrics {
            // The wrapped messages were measured with the old metrics.
            for v in &self.views {
                v.lines_memo.replace(None);
            }
        }
        self.metrics = ctx.ui_metrics;
        let toasts = self.toast_fade.sync(StyleSlot::Toast, &self.style, ctx);
        let parts = self
            .parts_fade
            .sync(StyleSlot::ToolbarItem, &self.style, ctx);
        if toasts || parts {
            self.retained
                .mark(iron_engine_core::core::dirty::Dirty::PAINT);
        }
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.retained
                .mark(iron_engine_core::core::dirty::Dirty::PAINT);
        }
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0));
        style.flex_grow = 1.0;
        let key = RetainedContainer::children_key(&self.content);
        if self.retained.clean(&self.content) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let mut children = Vec::with_capacity(self.content.len());
        for child in &mut self.content {
            children.push(child.layout(engine, ctx));
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &children);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn update_layout_boxes(&mut self, box_map: &HashMap<WidgetId, LayoutRect>) {
        if let Some(r) = box_map.get(&self.id) {
            if *r != self.last_rect.get() {
                self.last_rect.set(*r);
                self.layout_stack(false);
            }
        }
        for child in &mut self.content {
            child.update_layout_boxes(box_map);
        }
    }

    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _out: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn overlay_uses_window_viewport(&self) -> bool {
        true
    }

    fn z_layer(&self) -> u32 {
        10
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        for v in &self.views {
            let t = self.toast_rect(rect, v);
            let (look, content, action) = self.look(v, theme, t.height);
            out.push(iron_controls::widget_kit::style::paint_surface(
                theme,
                &look,
                t,
                clip,
                v.enter.value().clamp(0.0, 1.0),
            ));
            let n = &v.data.notification;
            let focused = self.focused == Some(v.data.id);
            if focused && !v.leaving {
                let mut p = shape(
                    t,
                    clip,
                    look.radii.to_array(),
                    Argb::TRANSPARENT,
                    Argb::TRANSPARENT,
                    0.0,
                );
                p.state_color = state_layer(content, theme.state_layers().focus);
                out.push(p);
            }
            for (part, bounds, color) in [
                (Part::Action, self.action_rect(t, n), action),
                (Part::Close, self.close_rect(t, n), content),
            ] {
                let Some(bounds) = bounds else { continue };
                let opacity = InteractionFlags {
                    hovered: self.hovered == Some((v.data.id, Some(part))),
                    pressed: self.pressed == Some((v.data.id, part)),
                    focused: false,
                }
                .opacity_with(false, &theme.state_layers());
                let mix = self.part_mix(theme, v.data.id, part, bounds.height);
                if !mix.is_empty() {
                    out.extend(mix.part(
                        bounds,
                        clip.intersect(t),
                        [bounds.height * 0.5; 4],
                        Some((color, opacity)),
                        v.enter.value().clamp(0.0, 1.0),
                    ));
                } else if opacity > 0.0 {
                    let r = bounds.height * 0.5;
                    let mut p = shape(
                        bounds,
                        clip.intersect(t),
                        [r; 4],
                        Argb::TRANSPARENT,
                        Argb::TRANSPARENT,
                        0.0,
                    );
                    p.state_color = state_layer(color, opacity);
                    out.push(p);
                }
            }
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let body = self.metrics.type_style(TypeRole::BodyMedium);
        let title_style = self.metrics.type_style(TypeRole::TitleSmall);
        let label = self.metrics.type_style(TypeRole::LabelLarge);
        for v in &self.views {
            let t = self.toast_rect(rect, v);
            let (_, content, action) = self.look(v, theme, t.height);
            let text_clip = clip.intersect(t).to_array();
            let n = &v.data.notification;
            let color = content.to_linear_f32_rgba();
            // In RTL the severity icon sits at the right edge and each
            // text line ends 12 dp before it.
            let icon_x = if self.rtl {
                t.x + t.width - PAD - ICON as f32
            } else {
                t.x + PAD
            };
            out.push(TextDrawCommand::icon(
                toast_icon(n.severity),
                icon_x,
                t.y + 14.0,
                ICON,
                color,
                text_clip,
            ));
            let x = t.x + PAD + ICON as f32 + 12.0;
            let text_end = icon_x - 12.0;
            let line_x = |text: &str, style: &iron_engine_core::core::metrics::TypeStyle| {
                if self.rtl {
                    text_end - styled_text_width(text, style)
                } else {
                    x
                }
            };
            let mut y = t.y + 12.0;
            let heading = match (&n.title, v.data.count) {
                (Some(title), c) if c > 1 => Some(format!("{title}  ×{c}")),
                (Some(title), _) => Some(title.clone()),
                (None, c) if c > 1 => Some(format!("×{c}")),
                (None, _) => None,
            };
            if let Some(heading) = heading {
                let heading_x = line_x(&heading, &title_style);
                out.push(TextDrawCommand::styled(
                    heading,
                    heading_x,
                    y + title_style.line_height * 0.5 + baseline_offset(title_style.size),
                    &title_style,
                    color,
                    text_clip,
                ));
                y += title_style.line_height;
            }
            for line in self.view_lines(t.width, v).iter() {
                out.push(TextDrawCommand::styled(
                    line,
                    line_x(line, &body),
                    y + body.line_height * 0.5 + baseline_offset(body.size),
                    &body,
                    color,
                    text_clip,
                ));
                y += body.line_height;
            }
            if let (Some(a), Some(r)) = (&n.action, self.action_rect(t, n)) {
                out.push(TextDrawCommand::styled(
                    a.label.clone(),
                    r.x + 12.0,
                    r.y + r.height * 0.5 + baseline_offset(label.size),
                    &label,
                    self.part_content(theme, v, Part::Action, r.height, action)
                        .to_linear_f32_rgba(),
                    text_clip,
                ));
            }
            if let Some(r) = self.close_rect(t, n) {
                out.push(TextDrawCommand::icon(
                    Md3IconPaths::CLOSE,
                    r.x + (r.width - CLOSE_ICON as f32) * 0.5,
                    r.y + (r.height - CLOSE_ICON as f32) * 0.5,
                    CLOSE_ICON,
                    self.part_content(theme, v, Part::Close, r.height, content)
                        .to_linear_f32_rgba(),
                    text_clip,
                ));
            }
        }
    }

    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hit_boxes: &mut Vec<WidgetHitBox>,
        box_map: &mut HashMap<WidgetId, LayoutRect>,
    ) {
        for v in self.views.iter().filter(|v| !v.leaving) {
            let t = self.toast_rect(rect, v);
            hit_boxes.push(WidgetHitBox {
                geometry: None,
                id: v.toast_id,
                rect: t,
                clip,
                z_layer: 10,
                is_focusable: true,
            });
            box_map.insert(v.toast_id, t);
        }
    }

    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        if let Some(index) = self.view_index(target) {
            return self.handle_toast_event(index, event, rect);
        }
        if target == self.id {
            return self.handle_event(event, rect);
        }
        for child in &mut self.content {
            let res = child.dispatch_event_to_target(target, event, rect);
            if res != EventResponse::Ignored {
                return res;
            }
        }
        EventResponse::Ignored
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if let DomEventKind::AccessibilityItem { target, .. } = event.kind {
            let hit = self.views.iter().filter(|v| !v.leaving).find_map(|v| {
                if target == v.action_id {
                    Some((v.data.id, Part::Action))
                } else if target == v.close_id {
                    Some((v.data.id, Part::Close))
                } else {
                    None
                }
            });
            if let Some((nid, part)) = hit {
                return self.trigger(nid, part);
            }
            if let Some(index) = self.view_index(target) {
                let t = self
                    .views
                    .get(index)
                    .map(|v| self.toast_rect(rect, v))
                    .unwrap_or_default();
                return self.handle_toast_event(index, &DomEvent::new(DomEventKind::Focus), t);
            }
        }
        EventResponse::Ignored
    }

    fn handle_global_shortcut(
        &mut self,
        event: &DomEvent,
        boxes: &HashMap<WidgetId, LayoutRect>,
    ) -> EventResponse {
        if let DomEventKind::KeyDown {
            key_code: TOAST_FOCUS_KEY,
            ctrl: false,
            alt: false,
            ..
        } = event.kind
        {
            if let Some(newest) = self.views.iter().rev().find(|v| !v.leaving) {
                request_focus(newest.toast_id);
                return EventResponse::Consumed;
            }
        }
        for child in self.content.iter_mut().rev() {
            let response = child.handle_global_shortcut(event, boxes);
            if response != EventResponse::Ignored {
                return response;
            }
        }
        EventResponse::Ignored
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.retained.mark(Dirty::PAINT);
        self.reduced = reduced;
        self.toast_fade.set_reduced_motion(reduced);
        self.parts_fade.set_reduced_motion(reduced);
        for v in &mut self.views {
            v.enter.set_reduced_motion(reduced);
            v.offset.set_reduced_motion(reduced);
        }
        for child in &mut self.content {
            child.set_reduced_motion(reduced);
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut active = false;
        for child in &mut self.content {
            active |= tick_child(child.as_mut(), dt);
        }
        let mut changed = self.sync(true);
        for v in &mut self.views {
            active |= v.enter.tick(dt);
            active |= v.offset.tick(dt);
        }
        let before = self.views.len();
        self.views
            .retain(|v| !(v.leaving && !v.enter.is_active() && v.enter.value() <= 0.01));
        if self.views.len() != before {
            changed = true;
            self.layout_stack(false);
            for v in &mut self.views {
                active |= v.offset.is_active();
            }
        }
        // Without a host the deadline is checked here (and only here).
        let polling = !self.views.is_empty() && self.controller.poll_timeouts();
        // The hot toast and part are looked up only when a state style
        // could show them.
        let hot = self
            .toast_fade
            .is_styled()
            .then(|| self.hot_toast())
            .flatten();
        active |= self.toast_fade.tick(|| hot, dt);
        let hot = self
            .parts_fade
            .is_styled()
            .then(|| self.hot_part())
            .flatten();
        active |= self.parts_fade.tick(|| hot, dt);
        active || changed || polling
    }

    fn accessibility_node(&self, _rect: LayoutRect) -> Option<AccessibleNode> {
        None
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let mut nodes = Vec::new();
        for v in self.views.iter().filter(|v| !v.leaving) {
            let t = self.toast_rect(rect, v);
            let n = &v.data.notification;
            nodes.push(
                AccessibleNode::new(v.toast_id, n.severity.role(), t)
                    .with_label(announcement(&v.data))
                    .with_focusable(true)
                    .with_focused(self.focused == Some(v.data.id)),
            );
            if let (Some(a), Some(r)) = (&n.action, self.action_rect(t, n)) {
                nodes.push(
                    AccessibleNode::new(v.action_id, AccessibilityRole::Button, r)
                        .with_label(a.label.clone())
                        .with_focusable(true),
                );
            }
            if let Some(r) = self.close_rect(t, n) {
                nodes.push(
                    AccessibleNode::new(v.close_id, AccessibilityRole::Button, r)
                        .with_label(self.strings.close)
                        .with_focusable(true),
                );
            }
        }
        nodes
    }
}
