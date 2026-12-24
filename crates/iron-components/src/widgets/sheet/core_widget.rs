//! The `Widget` implementation of `SheetCore` (layout, events, overlay
//! paint, accessibility), which both sheets delegate to.
//! Split out of `sheet.rs`; every public item keeps its
//! `iron_components::widgets::sheet` path.

use super::*;
use iron_engine_core::core::dirty::RetainedContainer;
use iron_engine_core::core::widget::tick_child;
use iron_engine_core::layout::engine::LayoutBoxes;

impl Widget for SheetCore {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    /// Clean when the sheet was laid out in the controller's current state,
    /// the page is clean and, while the panel shows, its content too (the
    /// content is laid out by the sheet, in its own subtree).
    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
            && !self.follow.is_pending()
            && self.laid_out_open.get() == Some(self.controller.is_open())
            && self.base.retained_layout()
            && self.base.layout_clean()
            && (!self.visible()
                || (self.panel.content.retained_layout() && self.panel.content.layout_clean()))
    }
    /// Idle with nothing moving (a drag, a wheel drag, the slide: each keeps
    /// the tick asking for frames, so the marks stay), no state change
    /// waiting, the page idle and, open, the content idle.
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick()
            && !self.follow.is_pending()
            && self.drag.is_none()
            && self.wheel_drag.is_none()
            && self.base.dirty_flags().is_some()
            && self.base.tick_idle()
            && (!self.controller.is_open()
                || (self.panel.content.dirty_flags().is_some() && self.panel.content.tick_idle()))
            && self.surface_fade.is_idle(|| self.surface_state())
    }
    fn requires_ordered_paint(&self) -> bool {
        self.visible() || self.base.requires_ordered_paint()
    }

    fn request_keyboard_reveal(&mut self, target: WidgetId) -> bool {
        if self.controller.is_open() && Self::owns(self.panel.content.as_ref(), target) {
            let found = self.panel.content.request_keyboard_reveal(target);
            self.raise_for(target) || found
        } else {
            self.base.request_keyboard_reveal(target)
        }
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn active_capture_widget(&self) -> Option<WidgetId> {
        if self.drag.is_some() {
            return Some(self.id);
        }
        if self.controller.is_open() {
            self.panel.content.active_capture_widget().or_else(|| {
                // The page keeps its captures under a standard sheet, and a
                // modal opened later in it (on top) keeps its own.
                (!self.modal || self.base_on_top())
                    .then(|| self.base.active_capture_widget())
                    .flatten()
            })
        } else {
            self.base.active_capture_widget()
        }
    }

    fn predictive_back(&mut self, progress: Option<f32>) -> bool {
        if !(self.modal && self.controller.is_open()) || self.base_on_top() {
            return self.base.predictive_back(progress);
        }
        if self.panel.content.predictive_back(progress) {
            self.retained.mark(Dirty::PAINT);
            return true;
        }
        self.back = progress
            .filter(|p| p.is_finite())
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        self.retained.mark(Dirty::PAINT);
        true
    }

    fn dismiss_active_modal(&mut self) -> bool {
        if !(self.modal && self.controller.is_open()) || self.base_on_top() {
            return self.base.dismiss_active_modal();
        }
        // A committed (or refused) predictive Back ends its preview.
        self.back = 0.0;
        self.retained.mark(Dirty::PAINT);
        if !self.panel.content.dismiss_active_modal() {
            self.set_by_user(SheetState::Hidden);
        }
        true
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.progress.set_motion(&ctx.motion);
        self.emerge.set_motion(&ctx.motion);
        // Read before the environment below, so a change of it (a
        // keyboard, a system bar) does not recall this layout.
        let start = engine.slot_cursor();
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        self.layout.set_context(ctx);
        // The scroll view around the content takes the panel height, so content
        // taller than the panel scrolls instead of being cut.
        self.layout.set_fill(true);
        self.glass = ctx.is_glass(md3_design::StyleSlot::Sheet);
        let state = self.surface_state();
        let surface = self
            .surface_fade
            .sync(self.surface_slot(), &self.style, ctx, || state);
        let parts = self
            .parts_fade
            .sync(StyleSlot::ToolbarItem, &self.style, ctx);
        if surface || parts {
            self.retained.mark(Dirty::PAINT);
        }
        if let Some(reduced) = engine.reduced_motion {
            if self.reduced != Some(reduced) {
                self.set_reduced_motion(reduced);
            }
        }
        let v = LayoutRect::new(0.0, 0.0, ctx.viewport_width, ctx.viewport_height);
        // A settled sheet follows a new window size or system area at once
        // (rotation, keyboard, bars): nothing else asks it for a tick.
        let before = self.target_progress();
        let settled = self.measured
            && self.drag.is_none()
            && self.wheel_drag.is_none()
            && (self.progress.value() - before).abs() < 0.5 * self.epsilon();
        self.viewport.set(v);
        // The keyboard counts as a bottom area here (Compose imePadding):
        // the content ends above it and the partial detent rises by it.
        // Both come from the general environment (CSS `env()`), which
        // also marks this layout as depending on it.
        let env = ctx.env();
        let mut insets = env.safe_area;
        let keyboard = env.keyboard_height;
        self.keyboard_lift.set((keyboard - insets[2]).max(0.0));
        insets[2] = insets[2].max(keyboard);
        self.insets.set(insets);
        if settled && self.target_progress() != before {
            self.progress.snap_to(self.target_progress());
        }
        if self.kind == Kind::Bottom && self.drag.is_none() {
            // First measurement: settles at the current detent without animating. Only the
            // first one: before, every opening of a closed sheet (height 0)
            // went through here in the click's layout and jumped to the target with
            // no intermediate frame (motion tracking).
            if !self.measured && self.progress.value() == 0.0 && self.controller.is_open() {
                self.progress.snap_to(self.target_progress());
            }
        }
        if v.height > 0.0 {
            self.measured = true;
        }
        // A standard sheet is permanent: while it is open its handle sits at
        // the foot of the window, so the content above ends where it starts
        // instead of hiding behind it (a short window made the last controls
        // of a page unreachable). Constant for every detent, so the page does
        // not jump when the sheet moves; half and full still cover the page,
        // as Material 3 allows. A modal sheet is an overlay and reserves nothing.
        let open = self.controller.is_open();
        let reserved = if self.kind == Kind::Bottom && !self.modal && open {
            self.sizes().peek_height + insets[2]
        } else {
            0.0
        };
        let style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0))
            .with_padding(0.0, 0.0, reserved, 0.0);
        let key = RetainedContainer::children_key(std::slice::from_ref(&self.base));
        if self.layout_clean() {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let _ = self.follow.take();
        self.laid_out_open.set(Some(open));
        let g = self.geo(v);
        let content_w = match self.kind {
            Kind::Bottom => self.max_width_limit().limit(v.width),
            Kind::Side => self.side_panel_width(v),
        };
        self.layout.layout(
            &mut self.panel.content,
            content_w,
            g.content.height.max(1.0),
        );
        let child = self.base.laid_out(engine, ctx);
        let parent = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent, &[child]);
        self.retained
            .record(engine, start, parent, ctx, &style, key)
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        std::slice::from_ref(&self.base)
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        std::slice::from_mut(&mut self.base)
    }

    fn visit_children_mut<'a>(&'a mut self, visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static))) {
        visit(self.base.as_mut());
        visit(self.panel.content.as_mut());
    }

    fn semantic_children(&self) -> Vec<&dyn Widget> {
        let mut out = Vec::new();
        let covered = self.modal && self.controller.is_open();
        // A modal opened later in the page covers this sheet: the
        // semantic tree shows it instead of the sheet's content.
        if !covered || self.base_on_top() {
            out.push(self.base.as_ref());
        }
        if self.panel_follows_page() {
            self.panel
                .node
                .replace(Some(self.panel_node(self.panel.id)));
            self.panel.controls.id.set(self.id);
            self.panel.controls.nodes.replace(self.control_nodes());
            out.push(&self.panel);
        } else if self.controller.is_open() && !(covered && self.base_on_top()) {
            out.push(self.panel.content.as_ref());
        }
        out
    }

    fn keyboard_focus_scope(&self) -> Option<KeyboardFocusScope> {
        if !(self.modal && self.controller.is_open()) || self.base_on_top() {
            return self.base.keyboard_focus_scope();
        }
        Some(crate::widgets::overlay_core::trap_scope(
            self.id,
            self.panel.content.as_ref(),
            true,
        ))
    }

    /// An open modal sheet, or an open popup in the page under it or
    /// in its panel (a menu, a select). Before, only the sheet's own state
    /// answered, so a popup of the page under a standard sheet was not seen.
    fn has_open_popup(&self) -> bool {
        (self.modal && self.controller.is_open())
            || iron_engine_core::core::widget::child_has_open_popup(self)
    }

    fn overlay_uses_window_viewport(&self) -> bool {
        true
    }

    fn overlay_is_modal(&self) -> bool {
        self.modal && self.visible()
    }

    fn modal_stamp(&self) -> u64 {
        self.stamp.track(self.modal && self.controller.is_open())
    }

    fn is_focusable(&self) -> bool {
        false
    }

    fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        let _ = r;
        (self.controller.is_open() && self.modal).then(|| self.panel_node(self.id))
    }

    fn virtual_accessibility_nodes(&self, _r: LayoutRect) -> Vec<AccessibleNode> {
        if self.panel_follows_page() {
            return Vec::new();
        }
        self.control_nodes()
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn ordered_paint(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        if overlay && self.visible() {
            let g = self.geo(clip);
            if let Some(scene) = self.layout.paint(
                self.panel.content.as_ref(),
                g.content,
                g.panel.intersect(clip),
                theme,
                false,
            ) {
                let own = primitives
                    .get(..primitives.len().saturating_sub(scene.primitives.len()))
                    .unwrap_or_default();
                let (matrix, opacity) = self.pose(g.panel);
                let moved = matrix != Affine2::IDENTITY || opacity < 1.0;
                if moved && (self.modal || !self.entrance.is_own()) {
                    // The scrim stays; the panel comes in, or shrinks with
                    // the predictive Back.
                    let scrim = own.len().min(usize::from(self.modal));
                    let (scrim, panel) = own.split_at(scrim);
                    iron_engine_core::scene::paint::append_paint(out, scrim, &[]);
                    let mut commands = Vec::new();
                    self.paint_panel(
                        &mut commands,
                        0,
                        panel,
                        text.get(..text.len().saturating_sub(scene.text.len()))
                            .unwrap_or_default(),
                        clip,
                        theme,
                    );
                    commands.extend(scene.commands.iter().cloned());
                    out.push(iron_engine_core::scene::paint::PaintCommand::Transform {
                        matrix,
                        clip,
                        opacity,
                        commands,
                    });
                    return;
                }
                let mut commands = Vec::new();
                self.paint_own(
                    &mut commands,
                    own,
                    // The panel's own text (side title, close icon) comes
                    // first; the content's text follows and is in `scene`.
                    text.get(..text.len().saturating_sub(scene.text.len()))
                        .unwrap_or_default(),
                    clip,
                    theme,
                );
                commands.extend(scene.commands.iter().cloned());
                out.push(iron_engine_core::scene::paint::PaintCommand::Transform {
                    matrix: Affine2::IDENTITY,
                    clip,
                    opacity: 1.0,
                    commands,
                });
                return;
            }
        }
        if overlay && self.visible() {
            self.paint_own(out, primitives, text, clip, theme);
            return;
        }
        iron_engine_core::scene::paint::append_paint(out, primitives, text);
    }

    fn render_overlay(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.viewport.set(clip);
        if !self.visible() {
            return;
        }
        let s = theme.scheme();
        let none = Argb::TRANSPARENT;
        let sizes = *self.sizes();
        let g = self.geo(clip);
        if self.modal {
            out.push(crate::widgets::overlay_core::scrim(
                clip,
                self.scrim_alpha(clip),
            ));
        }
        match self.kind {
            Kind::Bottom => {
                let r = sizes.bottom_corner_radius;
                out.push(
                    self.panel_shape(
                        theme,
                        g.panel,
                        clip,
                        [r, r, 0.0, 0.0],
                        theme
                            .slot_with(md3_design::StyleSlot::Sheet, 0.0, &self.style)
                            .fill,
                    ),
                );
                let inner = clip.intersect(g.panel);
                let flags = InteractionFlags {
                    focused: self.focused,
                    ..self.handle
                };
                let opacity = flags.opacity_with(false, &theme.state_layers());
                let target = self.handle_target(g.header);
                let mix = self.part_mix(theme, SheetPart::Handle, target.height);
                if !mix.is_empty() {
                    out.extend(mix.part(
                        target,
                        inner,
                        [target.height * 0.5; 4],
                        Some((s.on_surface_variant, opacity)),
                        1.0,
                    ));
                } else if opacity > 0.0 {
                    let mut p = shape(target, inner, [target.height * 0.5; 4], none, none, 0.0);
                    p.state_color = state_layer(s.on_surface_variant, opacity);
                    out.push(p);
                }
                let h = self.handle_visual(g.header);
                out.push(shape(
                    h,
                    inner,
                    [h.height * 0.5; 4],
                    with_opacity(mix.content(s.on_surface_variant), sizes.drag_handle_opacity),
                    none,
                    0.0,
                ));
                let opacity = self.close_flags.opacity_with(false, &theme.state_layers());
                let mix = self.part_mix(theme, SheetPart::Close, g.close.height);
                if !mix.is_empty() {
                    if self.shows_close() {
                        out.extend(mix.part(
                            g.close,
                            inner,
                            [g.close.height * 0.5; 4],
                            Some((s.on_surface_variant, opacity)),
                            1.0,
                        ));
                    }
                } else if opacity > 0.0 && self.shows_close() {
                    let mut p = shape(g.close, inner, [g.close.height * 0.5; 4], none, none, 0.0);
                    p.state_color = state_layer(s.on_surface_variant, opacity);
                    out.push(p);
                }
            }
            Kind::Side => {
                let r = sizes.side_corner_radius;
                let panel = theme.slot_with(self.surface_slot(), 0.0, &self.style);
                let fill = panel.fill;
                // The rounded corners and the divider face the content
                // (on the panel's left in LTR, its right in RTL).
                let radii = if self.modal {
                    crate::widgets::rtl_support::mirror_radii([r, 0.0, 0.0, r], self.rtl)
                } else {
                    [0.0; 4]
                };
                out.push(self.panel_shape(theme, g.panel, clip, radii, fill));
                if !self.modal {
                    let edge = crate::widgets::rtl_support::mirror_rect(
                        LayoutRect::new(g.panel.x, g.panel.y, 1.0, g.panel.height),
                        g.panel,
                        self.rtl,
                    );
                    let divider = panel.border.map_or(none, |(color, _)| color);
                    out.push(shape(edge, clip, [0.0; 4], divider, none, 0.0));
                }
                let flags = InteractionFlags {
                    focused: self.focused && self.shows_close(),
                    ..self.close_flags
                };
                let opacity = flags.opacity_with(false, &theme.state_layers());
                let mix = self.part_mix(theme, SheetPart::Close, g.close.height);
                if !mix.is_empty() {
                    if self.shows_close() {
                        out.extend(mix.part(
                            g.close,
                            clip.intersect(g.panel),
                            [g.close.height * 0.5; 4],
                            Some((s.on_surface_variant, opacity)),
                            1.0,
                        ));
                    }
                } else if opacity > 0.0 && self.shows_close() {
                    let mut p = shape(
                        g.close,
                        clip.intersect(g.panel),
                        [g.close.height * 0.5; 4],
                        none,
                        none,
                        0.0,
                    );
                    p.state_color = state_layer(s.on_surface_variant, opacity);
                    out.push(p);
                }
            }
        }
        if let Some(scene) = self.layout.paint(
            self.panel.content.as_ref(),
            g.content,
            g.panel.intersect(clip),
            theme,
            true,
        ) {
            out.extend(scene.primitives.iter().copied());
        }
    }

    fn render_overlay_text(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.visible() {
            return;
        }
        let s = theme.scheme();
        let g = self.geo(clip);
        let inner = g.panel.intersect(clip);
        if self.kind == Kind::Bottom && self.shows_close() {
            let icon = centered(g.close, 24.0, 24.0);
            out.push(TextDrawCommand::icon(
                md3_icons::Md3IconPaths::CLOSE,
                icon.x,
                icon.y,
                24,
                self.part_mix(theme, SheetPart::Close, g.close.height)
                    .content(s.on_surface_variant)
                    .to_linear_f32_rgba(),
                inner.to_array(),
            ));
        }
        if self.kind == Kind::Side {
            let style = self.metrics.type_style(TypeRole::TitleLarge);
            let pad = self.sizes().drag_handle_area * 0.5;
            // The title starts at the start edge and ends before the close
            // button (the right edge and the left button in RTL).
            let max = if self.rtl {
                (g.header.x + g.header.width - pad - (g.close.x + g.close.width)).max(1.0)
            } else {
                (g.close.x - (g.header.x + pad)).max(1.0)
            };
            let title_text = sheet_title(true, &self.title, UiStrings::of_theme(theme));
            let title = iron_engine_core::text::layout::ellipsize_weighted(
                title_text,
                style.size,
                style.weight,
                max,
            );
            let x = if self.rtl {
                g.header.x + g.header.width
                    - pad
                    - crate::widgets::expressive_support::styled_text_width(&title, &style)
            } else {
                g.header.x + pad
            };
            out.push(crate::widgets::expressive_support::styled_label_command(
                &title,
                x,
                g.header,
                &style,
                s.on_surface_variant,
                inner,
            ));
            if self.shows_close() {
                let icon = centered(g.close, 24.0, 24.0);
                out.push(TextDrawCommand::icon(
                    md3_icons::Md3IconPaths::CLOSE,
                    icon.x,
                    icon.y,
                    24,
                    self.part_mix(theme, SheetPart::Close, g.close.height)
                        .content(s.on_surface_variant)
                        .to_linear_f32_rgba(),
                    inner.to_array(),
                ));
            }
        }
        if let Some(scene) =
            self.layout
                .paint(self.panel.content.as_ref(), g.content, inner, theme, false)
        {
            out.extend(scene.text.iter().cloned());
        }
    }

    fn collect_overlay_hit_boxes(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        boxes: &mut LayoutBoxes,
    ) {
        self.viewport.set(clip);
        if !self.controller.is_open() {
            return;
        }
        let g = self.geo(clip);
        let base_z = u32::MAX / 2;
        if self.modal {
            hits.push(WidgetHitBox {
                geometry: None,
                id: self.id,
                rect: clip,
                clip,
                z_layer: base_z,
                is_focusable: false,
            });
        }
        hits.push(WidgetHitBox {
            geometry: None,
            id: self.id,
            rect: g.panel.intersect(clip),
            clip,
            z_layer: base_z,
            is_focusable: true,
        });
        if self.panel_follows_page() {
            // Its scroll action is sent to where the panel is.
            boxes.insert(self.panel.id, g.panel.intersect(clip));
        }
        let start = hits.len();
        self.layout.collect(
            self.panel.content.as_ref(),
            g.content,
            g.panel.intersect(clip),
            hits,
            boxes,
        );
        for hit in hits.iter_mut().skip(start) {
            hit.z_layer = hit.z_layer.saturating_add(base_z + 1);
        }
        iron_engine_core::core::widget::place_hit_boxes(
            self.pose(g.panel).0,
            clip,
            hits.get_mut(start..).unwrap_or_default(),
        );
    }

    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        // A standard bottom sheet above its handle covers the page: a
        // control revealed there for the keyboard must end above the panel.
        // Only the page: the panel content is laid out on its own boxes.
        match self.cover_line() {
            Some(y) => iron_engine_core::core::widget::with_obscured_from(y, || {
                self.base.prepare_layout(boxes)
            }),
            None => self.base.prepare_layout(boxes),
        }
    }

    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        match self.cover_line() {
            Some(y) => iron_engine_core::core::widget::with_obscured_from(y, || {
                self.base.update_layout_boxes(boxes)
            }),
            None => self.base.update_layout_boxes(boxes),
        }
        if self.controller.is_open() {
            let v = self.viewport.get();
            let g = self.geo(v);
            let mut embedded = LayoutBoxes::default();
            self.layout.collect(
                self.panel.content.as_ref(),
                g.content,
                g.panel.intersect(v),
                &mut Vec::new(),
                &mut embedded,
            );
            self.panel.content.update_layout_boxes(&embedded);
            self.measure_content(&embedded, v);
        }
    }

    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        r: LayoutRect,
    ) -> EventResponse {
        // Whatever the event changed in the sheet's own paint marks
        // it, also when the answer is `Ignored`; a response of the content
        // (laid out and painted by the sheet) marks its layout, as in
        // `Md3Modal`, or only the paint for focus moving into it.
        let before = self.paint_key();
        let content = self.controller.is_open() && Self::owns(self.panel.content.as_ref(), target);
        let response = self.dispatch(target, event, r);
        if content && response != EventResponse::Ignored {
            if matches!(event.kind, DomEventKind::Focus | DomEventKind::Blur) {
                self.retained.mark(Dirty::PAINT);
            } else {
                self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
            }
        }
        if self.paint_key() != before {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    fn handle_event(&mut self, event: &DomEvent, r: LayoutRect) -> EventResponse {
        let before = self.paint_key();
        let response = self.handle(event, r);
        if self.paint_key() != before {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    fn handle_global_shortcut(&mut self, event: &DomEvent, boxes: &LayoutBoxes) -> EventResponse {
        if self.modal && self.controller.is_open() {
            EventResponse::Consumed
        } else {
            self.base.handle_global_shortcut(event, boxes)
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = Some(reduced);
        self.retained.mark(Dirty::PAINT);
        self.progress.set_reduced_motion(reduced);
        self.emerge.set_reduced_motion(reduced);
        self.surface_fade.set_reduced_motion(reduced);
        self.parts_fade.set_reduced_motion(reduced);
        self.progress.set_target(self.target_progress());
        self.layout.set_reduced_motion(reduced);
        self.base.set_reduced_motion(reduced);
        self.panel.content.set_reduced_motion(reduced);
    }

    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.wake_binding.bind(&self.controller.0, wakeup.clone());
        self.base.set_wakeup_notifier(wakeup.clone());
        self.panel.content.set_wakeup_notifier(wakeup);
    }

    fn tick(&mut self, dt: f32) -> bool {
        if !self.controller.is_open() {
            self.back = 0.0;
        }
        if let Some(drag) = &mut self.drag {
            drag.velocity.advance(dt);
        }
        if let Some(mut wheel) = self.wheel_drag {
            wheel.idle += dt;
            wheel.velocity.advance(dt);
            if wheel.idle >= WHEEL_DRAG_SETTLE {
                self.wheel_drag = None;
                self.release_drag(wheel.velocity.value());
            } else {
                self.wheel_drag = Some(wheel);
            }
        }
        let moving = self.advance_panel(dt);
        let content = self.controller.is_open() && tick_child(self.panel.content.as_mut(), dt);
        // A press that has not moved yet asks for no frames (zero work at
        // rest); a moving drag and a scroll drag do.
        let dragging = self.drag.is_some_and(|d| d.moved);
        let _ = self.follow.take();
        // States are read only when a state style could show them.
        let state = self.surface_fade.is_styled().then(|| self.surface_state());
        let surface = self.surface_fade.tick(|| state.unwrap_or_default(), dt);
        let hot = self
            .parts_fade
            .is_styled()
            .then(|| self.hot_part())
            .flatten();
        let styling = surface | self.parts_fade.tick(|| hot, dt);
        if styling {
            self.retained.mark(Dirty::PAINT);
        }
        tick_child(self.base.as_mut(), dt)
            | content
            | moving
            | dragging
            | self.wheel_drag.is_some()
            | styling
    }

    fn collect_layout_diagnostics(
        &self,
        out: &mut Vec<(
            WidgetId,
            iron_engine_core::layout::engine::LayoutStabilization,
        )>,
    ) {
        self.base.collect_layout_diagnostics(out);
        if self.controller.is_open() {
            out.push((self.id, self.layout.status()));
            self.panel.content.collect_layout_diagnostics(out);
        }
    }
}

impl SheetCore {
    /// A standard sheet shares the reading order with its page: the page
    /// first, then the sheet over its end.
    fn panel_follows_page(&self) -> bool {
        self.controller.is_open() && !self.modal
    }

    /// The panel, for assistive technology. The content is laid out at the
    /// height of the expanded sheet, so a lower one publishes what lies below
    /// the window as the rest of a scroll: a page down raises the sheet.
    fn panel_node(&self, id: WidgetId) -> AccessibleNode {
        let g = self.geo(self.viewport.get());
        let role = if self.modal {
            AccessibilityRole::Dialog
        } else {
            AccessibilityRole::Group
        };
        let side = self.kind == Kind::Side;
        let mut node = AccessibleNode::new(id, role, g.panel)
            .with_modal(self.modal)
            .with_label(sheet_title(side, &self.title, self.strings).to_owned());
        if self.kind == Kind::Bottom {
            node = node.with_expanded(self.controller.state() == SheetState::Expanded);
            let below = g.content.y + g.content.height - (g.panel.y + g.panel.height);
            if below > 0.5 {
                node = node.with_scroll(AccessibleScroll {
                    y_max: below,
                    ..Default::default()
                });
            }
        }
        node
    }

    /// The handle and the close button, for assistive technology.
    fn control_nodes(&self) -> Vec<AccessibleNode> {
        if !self.controller.is_open() {
            return Vec::new();
        }
        let g = self.geo(self.viewport.get());
        match self.kind {
            Kind::Bottom => {
                let mut nodes = vec![AccessibleNode::new(
                    self.handle_id,
                    AccessibilityRole::Button,
                    self.handle_target(g.header).intersect(g.panel),
                )
                .with_label(self.strings.sheet_handle)
                .with_expanded(self.controller.state() == SheetState::Expanded)
                .with_focusable(true)];
                if self.shows_close() {
                    nodes.push(
                        AccessibleNode::new(
                            self.close_id,
                            AccessibilityRole::Button,
                            g.close.intersect(g.panel),
                        )
                        .with_label(self.strings.close),
                    );
                }
                nodes
            }
            Kind::Side if self.shows_close() => vec![AccessibleNode::new(
                self.close_id,
                AccessibilityRole::Button,
                g.close.intersect(g.panel),
            )
            .with_label(self.strings.close)
            .with_focusable(true)],
            Kind::Side => Vec::new(),
        }
    }

    /// Routes an event (see `dispatch_event_to_target`, which marks what it changed).
    fn dispatch(&mut self, target: WidgetId, event: &DomEvent, r: LayoutRect) -> EventResponse {
        let open = self.controller.is_open();
        let lifecycle = crate::widgets::overlay_core::is_lifecycle(event);
        if open {
            if target == self.panel.id {
                return match event.kind {
                    DomEventKind::KeyDown {
                        key_code: vk::PageDown,
                        ..
                    } if self.kind == Kind::Bottom => self.step(true),
                    _ => EventResponse::Ignored,
                };
            }
            if target == self.id {
                let response = self.handle_event(event, r);
                if response == EventResponse::Ignored && !self.modal {
                    return self.base.dispatch_event_to_target(target, event, r);
                }
                return response;
            }
            let pointer = matches!(
                event.kind,
                DomEventKind::PointerMove { .. }
                    | DomEventKind::PointerUp { .. }
                    | DomEventKind::PointerCancel
            );
            if self.drag.is_some() && pointer {
                // A body drag started over the content keeps the pointer.
                return self.handle_event(event, r);
            }
            if self.drag.is_none() && self.content_press.is_some() && pointer && target == self.id {
                // A sideways gesture handed back to the content: the
                // host still aims at the sheet (it held the pointer).
                let response = self.forward_to_content_press(event);
                if matches!(
                    event.kind,
                    DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel
                ) {
                    self.content_press = None;
                }
                return response;
            }
            if Self::owns(self.panel.content.as_ref(), target) {
                if let DomEventKind::Wheel { delta_y, .. } = event.kind {
                    if let Some(response) = self.nested_wheel(delta_y) {
                        return response;
                    }
                }
                // Only a response that changed something can have moved the
                // sheet's content: an ignored hover costs no layout.
                let panel = self.geo(self.viewport.get()).panel;
                let local = event.placed(self.pose(panel).0);
                let response = self
                    .panel
                    .content
                    .dispatch_event_to_target(target, &local, r);
                if response != EventResponse::Ignored {
                    self.layout.invalidate();
                    if matches!(event.kind, DomEventKind::PointerDown { .. }) {
                        // The content took the press; a vertical drag
                        // from here still moves the sheet (nested scroll).
                        self.note_content_press(target, event.client_x, event.client_y);
                    }
                } else if matches!(event.kind, DomEventKind::PointerDown { .. }) && self.visible() {
                    // Nothing in the content took the press: the body drags.
                    self.start_body_drag(event.client_x, event.client_y);
                    return EventResponse::Consumed;
                }
                return response;
            }
            if !self.modal {
                return self.base.dispatch_event_to_target(target, event, r);
            }
            // A modal opened later inside the page (a confirmation
            // dialog under the sheet in the tree) is on top and gets its
            // events; otherwise the page under the scrim is inert.
            let stamp = self.modal_stamp();
            return crate::widgets::overlay_core::route_under_modal(
                self.base.as_mut(),
                stamp,
                target,
                event,
                r,
            );
        }
        if Self::owns(self.panel.content.as_ref(), target) {
            return crate::widgets::overlay_core::route_closed_content(
                self.panel.content.as_mut(),
                target,
                event,
                r,
            );
        }
        if target == self.id && (lifecycle || self.visible()) {
            let response = self.handle_event(event, r);
            if response != EventResponse::Ignored {
                return response;
            }
        }
        self.base.dispatch_event_to_target(target, event, r)
    }

    fn handle(&mut self, event: &DomEvent, _: LayoutRect) -> EventResponse {
        match self.kind {
            Kind::Bottom => self.handle_bottom(event),
            Kind::Side => self.handle_side(event),
        }
    }
}
