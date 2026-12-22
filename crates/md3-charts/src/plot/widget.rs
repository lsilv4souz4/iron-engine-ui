//! `impl Widget for Md3Plot`.

use super::*;

impl<S: PlotSpec + 'static> Widget for Md3Plot<S> {
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        let radii = theme
            .slot_with(
                md3_design::app_style::StyleSlot::Chart,
                rect.height,
                &self.style_override(),
            )
            .radii
            .to_array();
        iron_engine_core::core::widget::FocusRing::Shape { rect, radii }
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    iron_engine_core::retained_leaf!(retained);

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.follow_locale(ctx);
        self.follow_direction(ctx);
        if self.metrics != ctx.ui_metrics {
            // The geometry measures texts: it only changes with other metrics (or with the
            // cache key: rectangle, data, title, legend).
            self.metrics = ctx.ui_metrics;
            *self.geo_cache.get_mut() = None;
            *self.label_cache.get_mut() = None;
        }
        let width = self
            .width
            .map(CssValue::Dp)
            .unwrap_or(CssValue::Percent(100.0));
        let mut style = FlexDivStyle::col()
            .with_width(width)
            .with_height(CssValue::Dp(self.height.unwrap_or_else(|| {
                self.spec.default_height(&self.metrics.components().chart)
            })));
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
        let adopted = self.raster.get_mut().texture.notice_finished();
        if adopted {
            self.retained.mark(Dirty::PAINT);
        }
        if self.reduced_motion {
            return adopted || followed;
        }
        let moving = self.entry.step(dt);
        if !moving {
            self.entry.position = self.entry.target;
            self.entry.velocity = 0.0;
        } else {
            self.retained.mark(Dirty::PAINT);
        }
        moving || adopted || followed
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if let Some(p) = self.background(theme, rect, clip) {
            out.push(p);
        }
        let m = self.metrics.components().chart;
        let s = theme.scheme();
        let geo = self.geo(rect);
        let clip_plot = geo.plot.intersect(clip);
        for (r, i) in &geo.legend {
            // The swatch leads the item, on its right right to left.
            let x = if self.rtl {
                r.x + r.width - m.swatch
            } else {
                r.x
            };
            let sw = LayoutRect::new(x, r.y + (r.height - m.swatch) * 0.5, m.swatch, m.swatch);
            Self::push_rect(
                out,
                sw,
                clip,
                self.spec.legend_color(theme, *i).to_linear_f32_rgba(),
                3.0,
            );
        }
        let mut tip = 0;
        if let Some((r, c)) = self.active {
            let sc = geo.scales();
            if let Some((hr, radius)) = self.spec.highlight(&sc, r, c) {
                let mut col = s.on_surface.to_linear_f32_rgba();
                col[3] = 0.16;
                Self::push_rect(out, hr, clip_plot, col, radius);
            }
            if let Some((px, py)) = self.spec.anchor(&sc, r, c) {
                Self::push_rect(
                    out,
                    LayoutRect::new(px - 6.0, py - 6.0, 12.0, 12.0),
                    clip_plot,
                    // style-variant: plot marks and tooltip box (content)
                    s.surface.to_linear_f32_rgba(),
                    6.0,
                );
                Self::push_rect(
                    out,
                    LayoutRect::new(px - 4.0, py - 4.0, 8.0, 8.0),
                    clip_plot,
                    self.spec.item_color(theme, r, c).to_linear_f32_rgba(),
                    4.0,
                );
            }
            if let Some((tr, _)) = self.tooltip_rect(&geo, rect) {
                let look = theme.slot(md3_design::app_style::StyleSlot::Tooltip, tr.height);
                out.push(iron_engine_core::scene::surface::paint_surface(
                    theme, &look, tr, clip, 1.0,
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
            let style = self.style(TypeRole::TitleSmall);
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
        let label = self.style(TypeRole::LabelSmall);
        let muted = s.on_surface_variant.to_linear_f32_rgba();
        for (y, text) in &geo.y_labels {
            let w = TextLayout::shape_styled(text, &label).width;
            // Right to left, the y labels are on the right.
            let x = if self.rtl {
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
        for (x, text) in &geo.x_labels {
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
        let names = self.spec.legend_in(&self.number_format, self.strings);
        for (r, i) in &geo.legend {
            let x = if self.rtl { r.x } else { r.x + m.swatch + 6.0 };
            out.push(TextDrawCommand::styled(
                names.get(*i).cloned().unwrap_or_default(),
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
        // Labels of the kind; during the entry they appear with its opacity.
        let alpha = if self.entry_settled() {
            1.0
        } else {
            self.entry_progress().clamp(0.0, 1.0)
        };
        if alpha > 0.0 {
            let plot_clip = geo.plot.intersect(clip).to_array();
            for k in self.kind_labels(rect, &geo, theme).iter() {
                let (l, w) = (&k.label, k.width);
                let style = self.style(l.role);
                let x = match l.align {
                    LabelAlign::Start => l.x,
                    LabelAlign::Center => l.x - w * 0.5,
                    LabelAlign::End => l.x - w,
                };
                let mut color = l.color.unwrap_or(s.on_surface).to_linear_f32_rgba();
                color[3] *= alpha;
                let clip_l = if self.spec.chrome() {
                    clip_arr
                } else {
                    plot_clip
                };
                out.push(TextDrawCommand::styled(
                    &k.text,
                    x,
                    l.y + style.size as f32 * 0.35,
                    &style,
                    color,
                    clip_l,
                ));
            }
        }
        let mut tip = 0;
        if let Some((r, text)) = self.tooltip_rect(&geo, rect) {
            let style = self.style(TypeRole::BodySmall);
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
            if !settled && self.paint_styled_entry(&geo, clip, theme, out) {
                // Cheap style drawn from the final raster.
            } else {
                // A kind that clamps the progress at 1 draws
                // the overshoot like the rest; the clamp here keeps the final
                // raster's key, so those frames rasterize nothing.
                let progress = match (settled, self.spec.overshoots()) {
                    (true, _) => 1.0,
                    (false, true) => self.entry_progress(),
                    (false, false) => self.entry_progress().min(1.0),
                };
                if let Some(t) = self.plot_texture(&geo, theme, progress) {
                    if let Some(cmd) = t.paint_command(geo.plot, clip) {
                        out.push(cmd);
                    }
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
            .with_description(Some(self.summary()))
            .with_focusable(true)
            .with_focused(self.focused);
        if let Some(text) = self.active_text() {
            node = node.with_value(text);
        }
        node.active_descendant = self.active.and_then(|(r, c)| self.value_cell_id(r, c));
        node.controls = vec![self.table_id];
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let geo = self.geo(rect);
        let sc = geo.scales();
        let table = self.table();
        let rows = table.rows.len();
        let mut out = Vec::new();
        let mut t = AccessibleNode::new(self.table_id, AccessibilityRole::Table, geo.plot)
            .with_label(fill(self.strings.chart_data_table, &[&self.title]));
        t.set_size = Some(rows + 1);
        out.push(t);
        for (c, h) in table.headers.iter().enumerate() {
            if let Some(id) = self.header_ids.get(c) {
                out.push(
                    AccessibleNode::new(*id, AccessibilityRole::ColumnHeader, geo.plot)
                        .with_label(h.clone())
                        .with_cell(0, c),
                );
            }
        }
        let cols = self.header_ids.len();
        let small = |x: f32, y: f32| LayoutRect::new(x - 4.0, y - 4.0, 8.0, 8.0);
        let active_cell = self.active.map(|(r, c)| (r, 1 + self.spec.item_cell(r, c)));
        for i in self.table_rows_window() {
            let Some((label, values)) = table.rows.get(i) else {
                continue;
            };
            let anchor = self
                .spec
                .anchor(&sc, i, self.column_with(i, 0))
                .map(|(x, y)| small(x, y))
                .unwrap_or(geo.plot);
            if let Some(row_id) = self.cell_id(i, cols) {
                out.push(
                    AccessibleNode::new(row_id, AccessibilityRole::Row, anchor)
                        .with_cell(i + 1, 0)
                        .with_position(i + 1, rows),
                );
            }
            if let Some(id) = self.cell_id(i, 0) {
                out.push(
                    AccessibleNode::new(id, AccessibilityRole::RowHeader, anchor)
                        .with_label(label.clone())
                        .with_cell(i + 1, 0),
                );
            }
            for (k, v) in values.iter().enumerate().take(cols.saturating_sub(1)) {
                let Some(id) = self.cell_id(i, 1 + k) else {
                    continue;
                };
                let text = match v {
                    TableValue::Num(n) => self.format_value(*n),
                    TableValue::Text(s) => s.clone(),
                };
                out.push(
                    AccessibleNode::new(id, AccessibilityRole::Cell, anchor)
                        .with_label(text)
                        .with_cell(i + 1, 1 + k)
                        .with_selected(active_cell == Some((i, 1 + k))),
                );
            }
        }
        out
    }
}

impl<S: PlotSpec> Md3Plot<S> {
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
            &self.style_override(),
            rect,
            clip,
        )
    }

    /// Local change over the chart slot: a plot without chrome has the small corner.
    fn style_override(&self) -> md3_design::app_style::StyleOverride {
        if self.spec.chrome() {
            md3_design::app_style::StyleOverride::NONE
        } else {
            md3_design::app_style::StyleOverride::NONE
                .corner(md3_design::tokens::CornerRole::ExtraSmall)
        }
    }

    /// The kind's labels, built and shaped once per
    /// geometry and theme. They were rebuilt on every paint (an idle hover
    /// over an 80 × 80 heatmap formatted, measured and colour-solved 6400
    /// labels, then shaped each again: ~40 ms a paint). Only the alpha of the
    /// entry changes between paints, and it is applied when emitting.
    pub(super) fn kind_labels(
        &self,
        rect: LayoutRect,
        geo: &PlotGeo,
        theme: &ThemeManager,
    ) -> Rc<[KindLabel]> {
        let mut h = DefaultHasher::new();
        self.geo_key(rect).hash(&mut h);
        crate::surface::theme_key(theme).hash(&mut h);
        let key = h.finish();
        if let Some((k, labels)) = self.label_cache.borrow().as_ref() {
            if *k == key {
                return Rc::clone(labels);
            }
        }
        let measure = |t: &str, role: TypeRole| self.text_width(t, role);
        let labels: Rc<[KindLabel]> = self
            .spec
            .labels_in(
                &geo.scales(),
                theme,
                &self.number_format,
                &measure,
                self.strings,
            )
            .into_iter()
            .map(|label| {
                let width = TextLayout::shape_styled(&label.text, &self.style(label.role)).width;
                KindLabel {
                    text: Arc::from(label.text.as_str()),
                    label,
                    width,
                }
            })
            .collect();
        *self.label_cache.borrow_mut() = Some((key, Rc::clone(&labels)));
        labels
    }

    /// The interaction state the paint reads.
    fn paint_state(&self) -> impl PartialEq {
        (self.focused, self.active)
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
                EventResponse::Consumed
            }
            DomEventKind::KeyDown { key_code, .. } => {
                if self.key(*key_code) {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerMove { x, y } => {
                let hit = self.hit(rect, *x, *y);
                if hit != self.active && (hit.is_some() || !self.focused) {
                    self.active = hit;
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if !self.focused && self.active.take().is_some() {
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
