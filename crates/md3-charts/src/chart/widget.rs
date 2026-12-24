//! `impl Widget for Md3Chart`.

use super::*;

impl Widget for Md3Chart {
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::slot(
            theme,
            rect,
            md3_design::app_style::StyleSlot::Chart,
        )
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    iron_engine_core::retained_leaf!(retained);

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The geometry measures text, so only other metrics
        // throw it away (as in `Md3Plot`); every layout pass did, and a
        // recalled layout rebuilt the geometry on the next paint.
        if self.metrics != ctx.ui_metrics {
            self.metrics = ctx.ui_metrics;
            *self.geo_cache.get_mut() = None;
        }
        self.follow_locale(ctx);
        // Nothing was mirrored right to left.
        let rtl = ctx.is_rtl();
        if rtl != self.rtl {
            self.mutate(|data| data.rtl = rtl);
        }
        let width = self
            .width
            .map(CssValue::Dp)
            .unwrap_or(CssValue::Percent(100.0));
        let mut style = FlexDivStyle::col()
            .with_width(width)
            .with_height(CssValue::Dp(self.height));
        style.flex_shrink = 0.0;
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn requires_ordered_paint(&self) -> bool {
        true
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        if reduced {
            self.entry.position = self.entry.target;
            self.entry.velocity = 0.0;
        }
        self.retained.mark(Dirty::PAINT);
    }

    fn set_wakeup_notifier(&mut self, wakeup: Arc<dyn Fn() + Send + Sync>) {
        // With a host to wake it, the plot is rasterized by the
        // conductor's compute executor.
        iron_engine_core::core::prop::Bind::wake(self.active_bind.as_ref(), &wakeup);
        self.wake = WakeCell(Some(wakeup));
    }

    fn tick(&mut self, dt: f32) -> bool {
        // The app moved the active point through the signal.
        let followed = self.follow_active_signal();
        // The rasterization job ended (its wake brought this tick):
        // one repaint adopts the pixels. Never asks for frames while waiting.
        let adopted = self.raster.get_mut().notice_finished();
        if adopted {
            self.retained.mark(Dirty::PAINT);
        }
        if self.reduced_motion {
            return adopted || followed;
        }
        let moving = self.entry.step(dt);
        if !moving {
            // Exactly at rest: painting goes back to the final rasterization.
            self.entry.position = self.entry.target;
            self.entry.velocity = 0.0;
        }
        if moving {
            self.retained.mark(Dirty::PAINT);
        }
        moving || adopted || followed
    }

    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.drag.map(|_| self.id)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.last_rect.set(rect);
        if let Some(p) = self.background(theme, rect, clip) {
            out.push(p);
        }
        let m = self.metrics.components().chart;
        let s = theme.scheme();
        let geo = self.geo(rect);
        let clip_plot = geo.plot.intersect(clip);
        // Legend: colour swatches.
        for (r, i) in &geo.legend {
            // The swatch leads the item, on its right right to left.
            let x = if self.rtl {
                r.x + r.width - m.swatch
            } else {
                r.x
            };
            let sw = LayoutRect::new(x, r.y + (r.height - m.swatch) * 0.5, m.swatch, m.swatch);
            let radius = if self.kind.is_radial() {
                m.swatch * 0.5
            } else {
                3.0
            };
            Self::push_rect(
                out,
                sw,
                clip,
                self.series_color(theme, *i).to_linear_f32_rgba(),
                radius,
            );
        }
        let mut tip = 0;
        if let Some((sidx, i)) = self.active {
            if let Some((px, py)) = self.point_position(&geo, sidx, i) {
                let color = self.series_color(theme, sidx).to_linear_f32_rgba();
                if matches!(self.kind, ChartKind::Line | ChartKind::Area) {
                    Self::push_rect(
                        out,
                        LayoutRect::new(px - 0.5, geo.plot.y, 1.0, geo.plot.height),
                        clip_plot,
                        // style-variant: chart marks and tooltip box (content)
                        s.outline.to_linear_f32_rgba(),
                        0.0,
                    );
                }
                if self.kind == ChartKind::Bar && !self.is_line_series(sidx) {
                    if let Some(bar) = self.bar_rect(&geo, sidx, i, 1.0) {
                        let mut c = s.on_surface.to_linear_f32_rgba();
                        c[3] = 0.16;
                        Self::push_rect(out, bar, clip_plot, c, 0.0);
                    }
                }
                Self::push_rect(
                    out,
                    LayoutRect::new(px - 6.0, py - 6.0, 12.0, 12.0),
                    clip_plot,
                    // style-variant: chart marks and tooltip box (content)
                    s.surface.to_linear_f32_rgba(),
                    6.0,
                );
                Self::push_rect(
                    out,
                    LayoutRect::new(px - 4.0, py - 4.0, 8.0, 8.0),
                    clip_plot,
                    color,
                    4.0,
                );
            }
            if let Some((r, _)) = self.tooltip_rect(&geo, rect) {
                let look = theme.slot(md3_design::app_style::StyleSlot::Tooltip, r.height);
                out.push(iron_engine_core::scene::surface::paint_surface(
                    theme, &look, r, clip, 1.0,
                ));
                tip = 1;
            }
        }
        let (_, t) = self.tip_counts.get();
        self.tip_counts.set((tip, t));
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let m = self.metrics.components().chart;
        let s = theme.scheme();
        let geo = self.geo(rect);
        let clip_arr = clip.to_array();
        if let Some(t) = geo.title {
            let style = self.type_style(TypeRole::TitleSmall);
            // Right to left, the title starts at the right.
            let x = if self.rtl {
                t.x + t.width - TextLayout::shape_styled(&self.title, &style).width
            } else {
                t.x
            };
            out.push(TextDrawCommand::styled(
                self.title.clone(),
                x,
                t.y + t.height * 0.5 + style.size as f32 * 0.35,
                &style,
                s.on_surface.to_linear_f32_rgba(),
                clip_arr,
            ));
        }
        let label = self.type_style(TypeRole::LabelSmall);
        let muted = s.on_surface_variant.to_linear_f32_rgba();
        // The value labels are on the right of the plot right to
        // left, and the secondary ones on its left.
        let mirrored = self.mirrored();
        for (_, y, text) in &geo.y_ticks {
            let w = TextLayout::shape_styled(text, &label).width;
            let x = if mirrored {
                geo.plot.x + geo.plot.width + 8.0
            } else {
                geo.plot.x - 8.0 - w
            };
            out.push(TextDrawCommand::styled(
                text.clone(),
                x,
                y + label.size as f32 * 0.35,
                &label,
                muted,
                clip_arr,
            ));
        }
        // Secondary axis on the right of the plot.
        for (_, y, text) in self.secondary_ticks(geo.plot) {
            let x = if mirrored {
                geo.plot.x - 8.0 - TextLayout::shape_styled(&text, &label).width
            } else {
                geo.plot.x + geo.plot.width + 8.0
            };
            out.push(TextDrawCommand::styled(
                text,
                x,
                y + label.size as f32 * 0.35,
                &label,
                muted,
                clip_arr,
            ));
        }
        for (x, text) in &geo.x_ticks {
            let w = TextLayout::shape_styled(text, &label).width;
            out.push(TextDrawCommand::styled(
                text.clone(),
                x - w * 0.5,
                geo.plot.y + geo.plot.height + 6.0 + label.size as f32,
                &label,
                muted,
                clip_arr,
            ));
        }
        for (r, i) in &geo.legend {
            let name = if self.kind.is_radial() {
                self.x_text(*i as f64)
            } else {
                self.series
                    .get(*i)
                    .map(|x| x.name.clone())
                    .unwrap_or_default()
            };
            let x = if self.rtl { r.x } else { r.x + m.swatch + 6.0 };
            out.push(TextDrawCommand::styled(
                name,
                x,
                r.y + r.height * 0.5 + label.size as f32 * 0.35,
                &label,
                s.on_surface.to_linear_f32_rgba(),
                clip_arr,
            ));
        }
        // What did not fit in the legend.
        if let Some((r, rest)) = geo.legend_more {
            out.push(TextDrawCommand::styled(
                self.legend_more_text(rest),
                r.x,
                r.y + r.height * 0.5 + label.size as f32 * 0.35,
                &label,
                muted,
                clip_arr,
            ));
        }
        let mut tip = 0;
        if let Some((r, text)) = self.tooltip_rect(&geo, rect) {
            let style = self.type_style(TypeRole::BodySmall);
            out.push(TextDrawCommand::styled(
                text,
                r.x + 8.0,
                r.y + r.height * 0.5 + style.size as f32 * 0.35,
                &style,
                theme
                    .slot(md3_design::app_style::StyleSlot::Tooltip, r.height)
                    .on_fill
                    .to_linear_f32_rgba(),
                clip_arr,
            ));
            tip = 1;
        }
        let (p, _) = self.tip_counts.get();
        self.tip_counts.set((p, tip));
    }

    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<PaintCommand>,
    ) {
        if overlay {
            iron_engine_core::scene::paint::append_paint(out, primitives, text);
            return;
        }
        // Background and legend, then the plot, then marker, tooltip and texts.
        let geo = self.geo(rect);
        let visible = !geo.plot.intersect(clip).is_empty();
        // The background (when the slot paints one) comes before the swatches.
        let background = usize::from(self.background(theme, rect, clip).is_some());
        let split = (background + geo.legend.len()).min(primitives.len());
        iron_engine_core::scene::paint::append_paint(
            out,
            primitives.get(..split).unwrap_or(&[]),
            &[],
        );
        if visible {
            let settled = self.entry_settled();
            if !settled && self.kind == ChartKind::Bar {
                self.paint_entry(&geo, clip, theme, out);
            } else if !settled && self.paint_styled_entry(&geo, clip, theme, out) {
                // Opt-in style drawn from the final raster.
            } else {
                // At rest, or the entry of a line/area/scatter/pie: the entry's
                // look (stroke, radius, angle) is not a transform of the
                // final image, so it rasterizes at the current progress.
                // The drawn values stop at the data; the
                // spring's overshoot drew lines up to 20 % past them, and its
                // frames drew again what the frame at 1 already drew.
                let progress = if settled {
                    1.0
                } else {
                    self.entry_progress().min(1.0)
                };
                if let Some(t) = self.plot_texture(&geo, theme, Layer::Full(progress.to_bits())) {
                    if let Some(cmd) = t.paint_command(geo.plot, clip) {
                        out.push(cmd);
                    }
                }
                if settled {
                    self.release_anim_texture();
                }
            }
        }
        iron_engine_core::scene::paint::append_paint(
            out,
            primitives.get(split..).unwrap_or(&[]),
            text,
        );
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Only a change of what the paint reads marks it (every event
        // did, so a pointer move over the same point repainted a settled
        // plot).
        let before = self.paint_state();
        let response = self.route_event(event, rect);
        if self.paint_state() != before {
            self.retained.mark(Dirty::PAINT);
            self.publish_active();
        }
        response
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
            .with_label(self.title.clone())
            .with_description(Some(self.described()))
            .with_focusable(true)
            .with_focused(self.focused);
        if let Some(text) = self.active_text() {
            node = node.with_value(text);
        }
        node.active_descendant = self.active.and_then(|(s, i)| self.value_cell_id(s, i));
        node.controls = vec![self.table_id];
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let geo = self.geo(rect);
        let mut out = Vec::new();
        let rows = self.rows();
        let mut table = AccessibleNode::new(self.table_id, AccessibilityRole::Table, geo.plot)
            .with_label(fill(self.strings.chart_data_table, &[&self.title]));
        table.set_size = Some(rows + 1);
        out.push(table);
        let headers: Vec<String> = std::iter::once(self.x_label.clone())
            .chain(self.series.iter().map(|s| s.name.clone()))
            .collect();
        for (c, h) in headers.into_iter().enumerate() {
            if let Some(id) = self.header_ids.get(c) {
                out.push(
                    AccessibleNode::new(*id, AccessibilityRole::ColumnHeader, geo.plot)
                        .with_label(h)
                        .with_cell(0, c),
                );
            }
        }
        self.push_legend_nodes(&geo, &mut out);
        let cols = self.columns();
        let small = |x: f32, y: f32| LayoutRect::new(x - 4.0, y - 4.0, 8.0, 8.0);
        for i in self.table_rows_window() {
            let Some(row_id) = self.cell_id(i, cols) else {
                continue;
            };
            let x = self
                .series
                .iter()
                .find_map(|s| s.points.get(i).map(|p| p.0))
                .unwrap_or(i as f64);
            let anchor = self
                .point_position(&geo, self.first_series_with(i, 0), i)
                .map(|(x, y)| small(x, y))
                .unwrap_or(geo.plot);
            // The row has a row index and no column; it claimed
            // cell (i + 1, 0), the cell of its row header.
            let mut row = AccessibleNode::new(row_id, AccessibilityRole::Row, anchor)
                .with_position(i + 1, rows);
            row.row_index = Some(i + 1);
            out.push(row);
            if let Some(id) = self.cell_id(i, 0) {
                out.push(
                    AccessibleNode::new(id, AccessibilityRole::RowHeader, anchor)
                        .with_label(self.x_text(x))
                        .with_cell(i + 1, 0),
                );
            }
            for (s, series) in self.series.iter().enumerate() {
                let Some(id) = self.cell_id(i, 1 + s) else {
                    continue;
                };
                let (label, bounds) = match series.points.get(i) {
                    Some((_, y)) => (
                        self.format_value(*y),
                        self.point_position(&geo, s, i)
                            .map(|(x, y)| small(x, y))
                            .unwrap_or(anchor),
                    ),
                    None => ("—".to_owned(), anchor),
                };
                out.push(
                    AccessibleNode::new(id, AccessibilityRole::Cell, bounds)
                        .with_label(label)
                        .with_cell(i + 1, 1 + s)
                        .with_selected(self.active == Some((s, i))),
                );
            }
        }
        out
    }
}

impl Md3Chart {
    /// The slot's background, pushed first by `render` and counted by
    /// `ordered_paint` (absent when the slot has no fill, border or shadow).
    fn background(
        &self,
        theme: &ThemeManager,
        rect: LayoutRect,
        clip: LayoutRect,
    ) -> Option<GpuPrimitiveInstance> {
        iron_engine_core::scene::surface::themed_surface(
            theme,
            md3_design::app_style::StyleSlot::Chart,
            &md3_design::app_style::StyleOverride::NONE,
            rect,
            clip,
        )
    }

    /// The summary, and the zoom window when there is one (a
    /// reader heard nothing about the zoom).
    fn described(&self) -> String {
        let summary = self.summary();
        match self.view {
            Some(v) => {
                let zoom = fill(
                    self.strings.chart_zoom,
                    &[&self.x_text(v.x0), &self.x_text(v.x1)],
                );
                format!("{summary}{zoom}")
            }
            None => summary,
        }
    }

    /// The legend as a list, one item per series (or slice) it
    /// shows; it was only drawn, so a reader could not list the series.
    fn push_legend_nodes(&self, geo: &ChartGeometry, out: &mut Vec<AccessibleNode>) {
        if geo.legend.is_empty() {
            return;
        }
        let mut ids = self.legend_ids.borrow_mut();
        let entries = geo.legend.len() + usize::from(geo.legend_more.is_some());
        while ids.len() < entries {
            ids.push(WidgetId::next());
        }
        let bounds = geo
            .legend
            .iter()
            .map(|(r, _)| *r)
            .reduce(|a, b| {
                let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
                let x1 = (a.x + a.width).max(b.x + b.width);
                let y1 = (a.y + a.height).max(b.y + b.height);
                LayoutRect::new(x0, y0, x1 - x0, y1 - y0)
            })
            .unwrap_or(geo.plot);
        out.push(
            AccessibleNode::new(self.legend_id, AccessibilityRole::List, bounds)
                .with_label(self.strings.chart_legend.to_owned()),
        );
        let n = entries;
        if let (Some((r, rest)), Some(id)) = (geo.legend_more, ids.get(geo.legend.len())) {
            out.push(
                AccessibleNode::new(*id, AccessibilityRole::ListItem, r)
                    .with_label(self.legend_more_text(rest))
                    .with_position(n, n),
            );
        }
        for (k, ((r, index), id)) in geo.legend.iter().zip(ids.iter()).enumerate() {
            let label = if self.kind.is_radial() {
                self.x_text(*index as f64)
            } else {
                self.series
                    .get(*index)
                    .map(|s| s.name.clone())
                    .unwrap_or_default()
            };
            out.push(
                AccessibleNode::new(*id, AccessibilityRole::ListItem, *r)
                    .with_label(label)
                    .with_position(k + 1, n),
            );
        }
    }

    /// The interaction state the paint reads.
    fn paint_state(&self) -> impl PartialEq {
        (self.focused, self.active, self.view, self.drag.is_some())
    }

    fn route_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        match &event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                if self.active.is_none() {
                    self.move_active(1);
                }
                EventResponse::Consumed
            }
            DomEventKind::Blur => {
                self.focused = false;
                self.drag = None;
                EventResponse::Consumed
            }
            DomEventKind::KeyDown {
                key_code, shift, ..
            } => {
                let shift = *shift || event.modifiers.shift;
                if self.key(*key_code, shift) {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerMove { x, y } => {
                self.pointer = (*x, *y);
                if let Some(d) = self.drag {
                    let geo = self.geo(rect);
                    let (dx, dy) = (*x - d.x, *y - d.y);
                    if dx.abs() + dy.abs() > 2.0 {
                        if let Some(m) = self.drag.as_mut() {
                            m.moved = true;
                        }
                    }
                    let v = d.view;
                    // The window follows the hand on a mirrored axis.
                    let sign = if self.mirrored() { 1.0 } else { -1.0 };
                    let fx = sign * (dx / geo.plot.width.max(1.0)) as f64;
                    let fy = (dy / geo.plot.height.max(1.0)) as f64;
                    self.view = Some(v);
                    self.pan_by(
                        fx,
                        if self.kind == ChartKind::Scatter {
                            fy
                        } else {
                            0.0
                        },
                    );
                    return EventResponse::Consumed;
                }
                let hit = self.hit(rect, *x, *y);
                if hit != self.active && (hit.is_some() || !self.focused) {
                    self.active = hit;
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if self.drag.is_none() && !self.focused && self.active.take().is_some() {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { x, y, button: 0 } => {
                if let Some(view) = self.view {
                    self.drag = Some(Drag {
                        x: *x,
                        y: *y,
                        view,
                        moved: false,
                    });
                }
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel => {
                if self.drag.take().is_some() {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::Wheel { .. } => {
                let (_, down) = event.kind.wheel_travel().unwrap_or_default();
                if !(event.modifiers.ctrl && self.kind.zoomable()) || down == 0.0 {
                    return EventResponse::Ignored;
                }
                let geo = self.geo(rect);
                let (xs, ys) = self.scales(&geo);
                let (px, py) = if event.client_x != 0.0 || event.client_y != 0.0 {
                    (event.client_x, event.client_y)
                } else {
                    self.pointer
                };
                let anchor = (xs.invert(px), ys.invert(py));
                // Up goes nearer.
                let factor = if down < 0.0 {
                    ZOOM_STEP
                } else {
                    1.0 / ZOOM_STEP
                };
                self.zoom_by(factor, Some(anchor));
                EventResponse::Consumed
            }
            DomEventKind::Pinch { scale, x, y, phase } => {
                if !self.kind.zoomable() || matches!(phase, GesturePhase::Cancelled) {
                    return EventResponse::Ignored;
                }
                let geo = self.geo(rect);
                let (xs, ys) = self.scales(&geo);
                self.zoom_by(*scale as f64, Some((xs.invert(*x), ys.invert(*y))));
                EventResponse::Consumed
            }
            DomEventKind::DoubleClick => {
                if self.reset_zoom() {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::Click => EventResponse::Consumed,
            _ => EventResponse::Ignored,
        }
    }
}
