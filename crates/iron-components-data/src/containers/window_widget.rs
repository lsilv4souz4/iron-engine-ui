//! Widget implementation of `Md3InternalWindow`.

use super::*;
use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::layout::engine::LayoutBoxes;

impl Md3InternalWindow {
    /// The resize handle under `(x, y)` for the window at `rect`, if any
    /// (never while minimized or maximized).
    fn resize_corner_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<ResizeCorner> {
        if self.is_minimized || self.is_maximized {
            return None;
        }
        let handle = self.metrics.components().window.resize_handle;
        let right_edge = x >= rect.x + rect.width - handle && x <= rect.x + rect.width + 4.0;
        let bottom_edge = y >= rect.y + rect.height - handle && y <= rect.y + rect.height + 4.0;
        if right_edge && bottom_edge {
            Some(ResizeCorner::BottomRight)
        } else if right_edge && y >= rect.y && y <= rect.y + rect.height {
            Some(ResizeCorner::Right)
        } else if bottom_edge && x >= rect.x && x <= rect.x + rect.width {
            Some(ResizeCorner::Bottom)
        } else {
            None
        }
    }
}

impl Widget for Md3InternalWindow {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.clean(self.children())
    }
    fn tick_idle(&self) -> bool {
        // A minimized window does not tick its content.
        let content = if self.is_minimized {
            !self.retained.flags().needs_tick()
        } else {
            self.retained.idle(self.children())
        };
        content && self.fade.is_idle(|| self.interaction_state())
    }
    // The frame's fields (position, size, title, state) are public and the
    // docking workspace writes them directly without a mark: repaint every
    // frame (the layout is keyed by what it reads).
    fn retains_paint(&self) -> bool {
        false
    }
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        use iron_engine_core::core::cursor::CursorIcon;
        let corner = if self.is_resizing {
            self.resize_corner
        } else {
            self.resize_corner_at(rect, point.x, point.y)
        };
        corner.map(|corner| match corner {
            ResizeCorner::Right => CursorIcon::EResize,
            ResizeCorner::Bottom => CursorIcon::SResize,
            ResizeCorner::BottomRight => CursorIcon::SeResize,
        })
    }
    fn collect_layout_diagnostics(
        &self,
        out: &mut Vec<(
            WidgetId,
            iron_engine_core::layout::engine::LayoutStabilization,
        )>,
    ) {
        if !self.is_minimized {
            if let Some(child) = &self.child {
                out.push((self.id, self.content_layout.status()));
                child.collect_layout_diagnostics(out);
            }
        }
    }
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        if self.is_minimized {
            Vec::new()
        } else {
            self.children().iter().map(|w| w.as_ref()).collect()
        }
    }
    fn accessibility_node(
        &self,
        r: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        Some(
            iron_engine_core::core::accessibility::AccessibleNode::new(
                self.id,
                iron_engine_core::core::accessibility::AccessibilityRole::Window,
                r,
            )
            .with_label(&self.title),
        )
    }
    /// Close/maximize/minimize visible and operable by AT.
    fn virtual_accessibility_nodes(
        &self,
        r: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        let tb = self.titlebar_rect(r);
        WindowControl::ALL
            .into_iter()
            .map(|control| {
                iron_engine_core::core::accessibility::AccessibleNode::new(
                    self.control_id(control),
                    iron_engine_core::core::accessibility::AccessibilityRole::Button,
                    self.control_target(control, tb),
                )
                .with_label(self.control_label_in(control, self.strings))
                .with_finger_area(
                    self.control_target(control, tb),
                    self.finger_target(control, tb),
                )
            })
            .collect()
    }
    /// The frame is not a Tab stop (the content is); the keyboard reaches the
    /// buttons through Ctrl+F4 (close), Ctrl+F9 (minimize) and Ctrl+F10
    /// (maximize), the same shortcuts as DockWorkspaceView.
    fn handle_global_shortcut(&mut self, event: &DomEvent, boxes: &LayoutBoxes) -> EventResponse {
        if let Some(child) = &mut self.child {
            let response = child.handle_global_shortcut(event, boxes);
            if response != EventResponse::Ignored {
                return response;
            }
        }
        let control = match event.kind {
            DomEventKind::KeyDown {
                key_code: vk::F4,
                ctrl: true,
                ..
            } => WindowControl::Close,
            DomEventKind::KeyDown {
                key_code: vk::F9,
                ctrl: true,
                ..
            } => WindowControl::Minimize,
            DomEventKind::KeyDown {
                key_code: vk::F10,
                ctrl: true,
                ..
            } => WindowControl::Maximize,
            _ => return EventResponse::Ignored,
        };
        self.activate_control(control);
        EventResponse::Consumed
    }
    fn collect_overlay_hit_boxes(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        hits: &mut Vec<iron_engine_core::core::interaction::WidgetHitBox>,
        boxes: &mut LayoutBoxes,
    ) {
        let start = hits.len();
        self.collect_content_boxes(r, c, hits, boxes);
        for hit in hits.get_mut(start..).unwrap_or_default() {
            hit.z_layer = 20 + hit.z_layer.min(99);
        }
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        if let Some(r) = boxes.get(&self.id) {
            self.update_content_geometry(*r);
        }
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        self.content_layout.invalidate();
        if target == self.id {
            let r = if self.bounds.get().is_empty() {
                rect
            } else {
                self.bounds.get()
            };
            return self.handle_event(event, r);
        }
        if self.is_minimized
            && !matches!(
                event.kind,
                DomEventKind::Blur | DomEventKind::PointerCancel | DomEventKind::PointerLeave
            )
        {
            return EventResponse::Ignored;
        }
        self.child.as_mut().map_or(EventResponse::Ignored, |child| {
            child.dispatch_event_to_target(target, event, rect)
        })
    }
    fn prepare_layout(&mut self, _: &LayoutBoxes) -> bool {
        false
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.content_layout.set_reduced_motion(reduced);
        self.fade.set_reduced_motion(reduced);
        self.controls_fade.set_reduced_motion(reduced);
        self.retained.mark(Dirty::ALL);
        if let Some(child) = &mut self.child {
            child.set_reduced_motion(reduced);
        }
    }
    fn tick(&mut self, dt: f32) -> bool {
        // Through the scheduler, so idle content is not visited and
        // content that stops reports idle (the window then rests).
        let content = !self.is_minimized
            && self.child.as_mut().is_some_and(|child| {
                iron_engine_core::core::widget::tick_child(child.as_mut(), dt)
            });
        let state = self.interaction_state();
        let frame = self.fade.tick(|| state, dt);
        let hot = self.hot_control();
        let controls = self.controls_fade.tick(|| hot, dt);
        content | frame | controls
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        // A touch window gives the title bar buttons 48 dp cells.
        self.touch = ctx.size_class() == iron_engine_core::css::WindowSizeClass::Compact;
        self.strings = ctx.strings();
        self.content_layout.set_context(ctx);
        let state = self.interaction_state();
        let frame = self.fade.sync(
            md3_design::app_style::StyleSlot::Window,
            &self.style,
            ctx,
            || state,
        );
        let controls = self.controls_fade.sync(
            md3_design::app_style::StyleSlot::ToolbarItem,
            &iron_controls::widget_kit::style::StyleOverride::NONE,
            ctx,
        );
        if frame || controls {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let titlebar_height = self.titlebar_height();
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            RetainedContainer::children_key(self.children()).hash(&mut hasher);
            self.is_minimized.hash(&mut hasher);
            hasher.finish()
        };
        // Stand-in for the record: the node below is built from a
        // `LayoutStyle`, so the frame's size and chrome go through here.
        let probe = FlexDivStyle::col()
            .with_width(CssValue::Dp(self.width))
            .with_height(CssValue::Dp(if self.is_minimized {
                titlebar_height
            } else {
                self.height
            }));
        if self.retained.clean(self.children()) {
            if let Some(node) = self.retained.recall(engine, ctx, &probe, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        if !self.is_minimized {
            if let Some(child) = &mut self.child {
                self.content_layout.layout(
                    child,
                    self.width,
                    (self.height - titlebar_height).max(0.0),
                );
            }
        }

        let style = iron_engine_core::layout::LayoutStyle {
            display: iron_engine_core::layout::Display::Flex,
            flex_direction: iron_engine_core::layout::FlexDirection::Column,
            size: iron_engine_core::layout::Size {
                width: iron_engine_core::layout::Length::Points(self.width),
                height: if self.is_minimized {
                    iron_engine_core::layout::Length::Points(self.titlebar_height())
                } else {
                    iron_engine_core::layout::Length::Points(self.height)
                },
            },
            padding: iron_engine_core::layout::Edges::new()
                .with(
                    iron_engine_core::layout::Edge::Top,
                    iron_engine_core::layout::Length::Points(self.titlebar_height()),
                )
                .with(
                    iron_engine_core::layout::Edge::Right,
                    iron_engine_core::layout::Length::Points(0.0),
                )
                .with(
                    iron_engine_core::layout::Edge::Bottom,
                    iron_engine_core::layout::Length::Points(0.0),
                )
                .with(
                    iron_engine_core::layout::Edge::Left,
                    iron_engine_core::layout::Length::Points(0.0),
                ),
            ..Default::default()
        };

        let node = engine.new_leaf_node(style);
        self.retained.record(engine, start, node, ctx, &probe, key)
    }

    fn z_layer(&self) -> u32 {
        20
    }

    fn active_capture_widget(&self) -> Option<WidgetId> {
        if self.is_dragging || self.is_resizing {
            Some(self.id)
        } else {
            if self.is_minimized {
                None
            } else {
                self.child
                    .as_ref()
                    .and_then(|child| child.active_capture_widget())
            }
        }
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let eff = clip.intersect(rect);

        self.bounds.set(rect);

        // 1. Main surface of the floating window: the theme's `Window` slot.
        let mut window = iron_controls::widget_kit::style::resolve(
            theme,
            md3_design::app_style::StyleSlot::Window,
            &self.style,
            rect.height,
        );
        self.fade
            .mix(
                theme,
                md3_design::app_style::StyleSlot::Window,
                &self.style,
                rect.height,
                || self.interaction_state(),
            )
            .apply(&mut window);
        let surface =
            iron_controls::widget_kit::style::paint_surface(theme, &window, rect, eff, 1.0);
        instances.push(surface);

        // 2. Title bar
        let tb = self.titlebar_rect(rect);
        let eff_tb = clip.intersect(tb);
        let bar = theme.slot(md3_design::app_style::StyleSlot::WindowTitleBar, tb.height);
        let mut title =
            iron_controls::widget_kit::style::paint_surface(theme, &bar, tb, eff_tb, 1.0);
        title.corner_radii = [window.radii.top_left, window.radii.top_right, 0.0, 0.0];
        instances.push(title);

        // 3. Control buttons: MD3 state layer (hover 8 %, pressed 10 %).
        // Opacities from the theme's central value.
        let levels = theme.state_layers();
        for control in WindowControl::ALL {
            let bounds = self.control_rect(control, tb);
            let radii =
                [md3_design::shape::ShapeTokens::concentric(window.radii.top_left, -1.0); 4];
            let own = if self.pressed_control == Some(control) {
                levels.press
            } else if self.hovered_control == Some(control) {
                levels.hover
            } else {
                0.0
            };
            let mix = self.control_mix(theme, control, bounds.height);
            let (layer, opacity, radii) = if mix.is_empty() {
                (s.on_surface_variant, own, radii)
            } else {
                // The fill, border and corners the state sets, under the
                // state layer: the button paints no container at rest.
                let mut item =
                    theme.slot(md3_design::app_style::StyleSlot::ToolbarItem, bounds.height);
                item.fill = Argb::TRANSPARENT;
                item.border = None;
                let [top_left, top_right, bottom_right, bottom_left] = radii;
                item.radii = md3_design::tokens::CornerRadius4 {
                    top_left,
                    top_right,
                    bottom_right,
                    bottom_left,
                };
                mix.apply(&mut item);
                let (border, width) = item.border.unwrap_or((Argb::TRANSPARENT, 0.0));
                if item.fill.a() > 0 || width > 0.0 {
                    instances.push(GpuPrimitiveInstance {
                        bounds: bounds.to_array(),
                        clip_bounds: eff_tb.to_array(),
                        corner_radii: item.radii.to_array(),
                        bg_color: item.fill.to_linear_f32_rgba(),
                        border_color: border.to_linear_f32_rgba(),
                        notch_data: [0.0, 0.0, width, 0.0],
                        ..Default::default()
                    });
                }
                (
                    mix.layer_color(s.on_surface_variant),
                    mix.layer_opacity(own),
                    item.radii.to_array(),
                )
            };
            if opacity <= 0.0 {
                continue;
            }
            let mut color = layer.to_linear_f32_rgba();
            color[3] *= opacity;
            instances.push(GpuPrimitiveInstance {
                bounds: bounds.to_array(),
                clip_bounds: eff_tb.to_array(),
                corner_radii: radii,
                bg_color: color,
                ..Default::default()
            });
        }

        // 4. Render the child content unless minimized
        if !self.is_minimized {
            if let Some(child) = &self.child {
                let content_rect = LayoutRect {
                    x: rect.x,
                    y: rect.y + self.titlebar_height(),
                    width: rect.width,
                    height: (rect.height - self.titlebar_height()).max(0.0),
                };
                if let Some(scene) =
                    self.content_layout
                        .paint(child.as_ref(), content_rect, eff, theme, true)
                {
                    instances.extend(scene.primitives.iter().copied());
                } else {
                    child.render(content_rect, eff.intersect(content_rect), theme, instances);
                }
            }
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let tb = self.titlebar_rect(rect);
        let eff_tb = clip.intersect(tb);

        // Window title
        let title_style = self.metrics.type_style(TypeRole::TitleSmall);
        text_commands.push(iron_engine_core::core::widget::TextDrawCommand::styled(
            iron_engine_core::text::layout::ellipsize_weighted(
                &self.title,
                title_style.size,
                title_style.weight,
                (tb.width - 112.0).max(0.0),
            ),
            tb.x + 14.0,
            tb.y + tb.height * 0.5 + baseline_offset(title_style.size),
            &title_style,
            s.on_surface.to_linear_f32_rgba(),
            eff_tb
                .intersect(LayoutRect::new(
                    tb.x + 14.0,
                    tb.y,
                    (tb.width - 112.0).max(0.0),
                    tb.height,
                ))
                .to_array(),
        ));

        // MD3 icons (Material Symbols or SVG) instead of 'x', '+', '-'.
        for control in WindowControl::ALL {
            let r = self.control_rect(control, tb);
            let icon_color = self
                .control_mix(theme, control, r.height)
                .content(s.on_surface_variant);
            text_commands.push(self.control_icon(
                control,
                r.x + (r.width - 18.0) * 0.5,
                r.y + (r.height - 18.0) * 0.5,
                icon_color.to_linear_f32_rgba(),
                eff_tb.to_array(),
            ));
        }

        // Texts of the child components
        if !self.is_minimized {
            if let Some(child) = &self.child {
                let content_rect = LayoutRect {
                    x: rect.x,
                    y: rect.y + self.titlebar_height(),
                    width: rect.width,
                    height: (rect.height - self.titlebar_height()).max(0.0),
                };
                let eff = clip.intersect(rect);
                if let Some(scene) =
                    self.content_layout
                        .paint(child.as_ref(), content_rect, eff, theme, false)
                {
                    text_commands.extend(scene.text.iter().cloned());
                } else {
                    child.render_text(
                        content_rect,
                        eff.intersect(content_rect),
                        theme,
                        text_commands,
                    );
                }
            }
        }
    }

    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[iron_engine_core::core::widget::TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        if !overlay && !self.is_minimized {
            if let Some(child) = &self.child {
                let content_rect = LayoutRect::new(
                    rect.x,
                    rect.y + self.titlebar_height(),
                    rect.width,
                    (rect.height - self.titlebar_height()).max(0.0),
                );
                if let Some(scene) = self.content_layout.paint(
                    child.as_ref(),
                    content_rect,
                    clip.intersect(rect),
                    theme,
                    false,
                ) {
                    // The content is the tail `render`/`render_text`
                    // appended from this same cached frame. Slice it off only
                    // when that holds; otherwise paint flat rather than
                    // duplicating or dropping primitives.
                    let chrome = primitives.len().checked_sub(scene.primitives.len());
                    let chrome_text = text.len().checked_sub(scene.text.len());
                    if let (Some(p), Some(t)) = (chrome, chrome_text) {
                        if primitives.get(p..) == Some(&scene.primitives[..])
                            && text.get(t..) == Some(&scene.text[..])
                        {
                            iron_engine_core::scene::paint::append_paint(
                                out,
                                primitives.get(..p).unwrap_or_default(),
                                text.get(..t).unwrap_or_default(),
                            );
                            out.extend(scene.commands.iter().cloned());
                            return;
                        }
                    }
                }
            }
        }
        iron_engine_core::scene::paint::append_paint(out, primitives, text);
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        if let Some(child) = &self.child {
            std::slice::from_ref(child)
        } else {
            &[]
        }
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        if let Some(child) = &mut self.child {
            std::slice::from_mut(child)
        } else {
            &mut []
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let tb = self.titlebar_rect(rect);
        let mut hover_changed = false;

        match event.kind {
            // The screen reader triggers the virtual buttons.
            DomEventKind::AccessibilityItem { target, activate } => {
                if let Some(control) = WindowControl::ALL
                    .into_iter()
                    .find(|c| self.control_id(*c) == target)
                {
                    if activate {
                        self.activate_control(control);
                    }
                    return EventResponse::Consumed;
                }
            }
            DomEventKind::PointerDown { x, y, .. } => {
                // Buttons act on PointerUp inside the same button: a drag
                // started over the X no longer closes the window.
                if let Some(control) = self.control_at(tb, x, y) {
                    self.pressed_control = Some(control);
                    self.retained.mark(Dirty::PAINT | Dirty::TEXT);
                    return EventResponse::Consumed;
                }

                // Drag by the title bar
                if tb.contains_point(x, y) {
                    self.is_dragging = true;
                    self.retained.mark(Dirty::PAINT | Dirty::TEXT);
                    self.drag_offset = Some((x - self.x, y - self.y));
                    return EventResponse::Consumed;
                }

                // Interactive resize by edges and corner (unless minimized or maximized)
                if let Some(c) = self.resize_corner_at(rect, x, y) {
                    self.is_resizing = true;
                    self.retained.mark(Dirty::PAINT | Dirty::TEXT);
                    self.resize_corner = Some(c);
                    self.resize_start_bounds = Some((self.x, self.y, self.width, self.height));
                    self.resize_start_pointer = Some((x, y));
                    return EventResponse::Consumed;
                }
            }

            DomEventKind::PointerMove { x, y } => {
                let hovered = (!self.is_dragging && !self.is_resizing)
                    .then(|| self.control_at(tb, x, y))
                    .flatten();
                hover_changed = hovered != self.hovered_control;
                if hover_changed {
                    self.retained.mark(Dirty::PAINT | Dirty::TEXT);
                }
                self.hovered_control = hovered;
                if self.is_dragging {
                    if let Some((ox, oy)) = self.drag_offset {
                        self.retained
                            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
                        self.x = (x - ox).max(0.0);
                        self.y = (y - oy).max(0.0);
                        return EventResponse::Consumed;
                    }
                } else if self.is_resizing {
                    if let (Some(corner), Some((_, _, start_w, start_h)), Some((px, py))) = (
                        self.resize_corner,
                        self.resize_start_bounds,
                        self.resize_start_pointer,
                    ) {
                        self.retained
                            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
                        let dx = x - px;
                        let dy = y - py;
                        match corner {
                            ResizeCorner::Right => {
                                self.width = (start_w + dx).max(self.min_width);
                            }
                            ResizeCorner::Bottom => {
                                self.height = (start_h + dy).max(self.min_height);
                            }
                            ResizeCorner::BottomRight => {
                                self.width = (start_w + dx).max(self.min_width);
                                self.height = (start_h + dy).max(self.min_height);
                            }
                        }
                        return EventResponse::Consumed;
                    }
                }
            }

            DomEventKind::PointerLeave => {
                hover_changed = self.hovered_control.take().is_some();
                if hover_changed {
                    self.retained.mark(Dirty::PAINT | Dirty::TEXT);
                }
            }
            DomEventKind::PointerCancel | DomEventKind::Blur => {
                self.retained.mark(Dirty::PAINT | Dirty::TEXT);
                self.pressed_control = None;
                self.hovered_control = None;
                self.is_dragging = false;
                self.is_resizing = false;
                self.drag_offset = None;
                self.resize_corner = None;
                self.resize_start_bounds = None;
                self.resize_start_pointer = None;
                return EventResponse::Handled;
            }
            DomEventKind::PointerUp { x, y, .. } => {
                if let Some(control) = self.pressed_control.take() {
                    self.retained.mark(Dirty::PAINT | Dirty::TEXT);
                    if self.press_target(control, tb).contains_point(x, y) {
                        self.activate_control(control);
                    }
                    return EventResponse::Consumed;
                }
                if self.is_dragging {
                    self.retained.mark(Dirty::PAINT | Dirty::TEXT);
                    self.is_dragging = false;
                    self.drag_offset = None;
                    return EventResponse::Consumed;
                }
                if self.is_resizing {
                    self.retained.mark(Dirty::PAINT | Dirty::TEXT);
                    self.is_resizing = false;
                    self.resize_corner = None;
                    self.resize_start_bounds = None;
                    self.resize_start_pointer = None;
                    return EventResponse::Consumed;
                }
            }

            _ => {}
        }

        // Forward events to the inner content
        let hover = if hover_changed {
            EventResponse::Handled
        } else {
            EventResponse::Ignored
        };
        let content_rect = self.content_rect(rect);
        if !self.is_minimized {
            if let Some(child) = &mut self.child {
                return child.handle_event(event, content_rect).merge(hover);
            }
        }

        hover
    }
}
