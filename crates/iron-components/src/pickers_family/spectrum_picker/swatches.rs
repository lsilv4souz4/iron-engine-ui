//! `Swatches`: the preset and recent color rows.
//! Split out of `spectrum_picker.rs`; every public item keeps its
//! `crate::widgets::spectrum_picker` path.

use super::*;
use iron_engine_core::core::keyboard::vk;

debug_part!(Swatches);

pub(super) struct SwatchGeometry {
    columns: usize,
    title: f32,
    height: f32,
    swatch: f32,
    gap: f32,
}

impl SwatchGeometry {
    pub(super) fn new(width: f32, presets: usize, recent: usize, metrics: UiMetrics) -> Self {
        let sizes = metrics.components().spectrum;
        let (swatch, gap) = (sizes.swatch, sizes.swatch_gap);
        let columns = (((width + gap) / (swatch + gap)).floor() as usize).max(1);
        let title = metrics.type_style(TypeRole::LabelSmall).line_height + 6.0;
        let section = |n: usize| {
            let rows = n.div_ceil(columns);
            title + rows as f32 * swatch + rows.saturating_sub(1) as f32 * gap
        };
        let mut height = section(presets);
        if recent > 0 {
            height += 12.0 + section(recent);
        }
        Self {
            columns,
            title,
            height,
            swatch,
            gap,
        }
    }
    /// Box of the swatch `index` of section `section` (0 = presets).
    pub(super) fn cell(
        &self,
        r: LayoutRect,
        presets: usize,
        section: usize,
        index: usize,
    ) -> LayoutRect {
        let rows = presets.div_ceil(self.columns);
        let top = if section == 0 {
            r.y
        } else {
            r.y + self.title + rows as f32 * (self.swatch + self.gap) - self.gap + 12.0
        };
        LayoutRect::new(
            r.x + (index % self.columns) as f32 * (self.swatch + self.gap),
            top + self.title + (index / self.columns) as f32 * (self.swatch + self.gap),
            self.swatch,
            self.swatch,
        )
    }
    /// What a press on swatch `index` takes: its cell on the 48 dp
    /// pitch, the drawing and half the gap on each side. The swatches are
    /// virtual items, so the touch hit test does not grow them; this does.
    pub(super) fn target(
        &self,
        r: LayoutRect,
        presets: usize,
        section: usize,
        index: usize,
    ) -> LayoutRect {
        let c = self.cell(r, presets, section, index);
        let half = self.gap * 0.5;
        LayoutRect::new(
            c.x - half,
            c.y - half,
            c.width + self.gap,
            c.height + self.gap,
        )
    }
}

pub(super) struct Swatches {
    pub(super) id: WidgetId,
    shared: Shared,
    pub(super) retained: Retained,
    metrics: UiMetrics,
    focused: bool,
    focus_index: usize,
    /// Ids of the virtual nodes: presets, then recents.
    ids: Vec<WidgetId>,
    watch: Option<Watch>,
}

impl Swatches {
    #[cfg_attr(feature = "inspector", track_caller)]
    pub(super) fn new(shared: Shared) -> Self {
        let retained = Retained::new();
        let (presets, recent) = {
            let core = shared.borrow();
            (core.presets.len(), core.recent)
        };
        let watch = recent.map(|signal| {
            let flags = retained.handle();
            Watch::new(move || {
                let _ = signal.with(|v| v.len());
                flags.mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TICK);
            })
        });
        let fixed = shared.borrow().fixed;
        let id = |n: usize| {
            fixed.map_or_else(WidgetId::next, |p| WidgetId::from_key((p.0, "swatch", n)))
        };
        Self {
            id: fixed.map_or_else(WidgetId::next, |p| WidgetId::from_key((p.0, "swatches"))),
            shared,
            retained,
            metrics: UiMetrics::default(),
            focused: false,
            focus_index: 0,
            ids: (0..presets + RECENT_MAX).map(id).collect(),
            watch,
        }
    }

    /// All swatches: (section, index in section, color).
    fn items(&self) -> Vec<(usize, usize, Argb)> {
        let core = self.shared.borrow();
        let mut items: Vec<(usize, usize, Argb)> = core
            .presets
            .iter()
            .enumerate()
            .map(|(i, c)| (0, i, *c))
            .collect();
        if let Some(recent) = core.recent {
            let colors = recent.with(|v| v.clone());
            items.extend(
                colors
                    .into_iter()
                    .take(RECENT_MAX)
                    .enumerate()
                    .map(|(i, c)| (1, i, c)),
            );
        }
        items
    }

    fn counts(&self) -> (usize, usize) {
        let core = self.shared.borrow();
        let recent = core
            .recent
            .map_or(0, |s| s.with(|v| v.len()).min(RECENT_MAX));
        (core.presets.len(), recent)
    }

    fn geometry(&self, r: LayoutRect) -> SwatchGeometry {
        let (presets, recent) = self.counts();
        SwatchGeometry::new(r.width, presets, recent, self.metrics)
    }

    fn select(&mut self, color: Argb) -> EventResponse {
        let mut core = self.shared.borrow_mut();
        core.user_set_argb(color);
        core.confirm = true;
        drop(core);
        self.retained.mark(Dirty::PAINT);
        EventResponse::Consumed
    }
}

impl Widget for Swatches {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_focusable(&self) -> bool {
        true
    }
    iron_engine_core::retained_leaf!(retained);
    fn retains_paint(&self) -> bool {
        false
    }
    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        if let Some(watch) = &self.watch {
            watch.set_wake(wake);
        }
    }
    fn tick(&mut self, _dt: f32) -> bool {
        if self.watch.as_ref().is_some_and(Watch::take) {
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        false
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        let metrics = self.metrics;
        let (presets, recent) = self.counts();
        let mut style = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
        style.flex_shrink = 0.0;
        let key = iron_engine_core::layout::engine::layout_key(&(presets, recent));
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_height_measured_node(&style, ctx, move |width| {
                SwatchGeometry::new(width, presets, recent, metrics).height
            })
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let geometry = self.geometry(r);
        let presets = self.shared.borrow().presets.len();
        let current = self.shared.borrow().argb();
        for (n, (section, index, color)) in self.items().into_iter().enumerate() {
            let cell = geometry.cell(r, presets, section, index);
            if color.a() < 255 {
                checker(out, cell, clip, theme);
            }
            let selected = color == current;
            out.push(shape(
                cell,
                clip,
                geometry.swatch * 0.5,
                color,
                if selected {
                    s.primary
                } else {
                    s.outline_variant
                },
                if selected { 2.0 } else { 1.0 },
            ));
            if self.focused && n == self.focus_index {
                let ring = LayoutRect::new(
                    cell.x - 3.0,
                    cell.y - 3.0,
                    cell.width + 6.0,
                    cell.height + 6.0,
                );
                out.push(shape(
                    ring,
                    clip,
                    geometry.swatch * 0.5 + 3.0,
                    Argb::TRANSPARENT,
                    s.secondary,
                    2.0,
                ));
            }
        }
    }

    fn render_text(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let geometry = self.geometry(r);
        let (presets, recent) = self.counts();
        let strings = self.shared.borrow().strings;
        let style = self.metrics.type_style(TypeRole::LabelSmall);
        let color = theme.scheme().on_surface_variant.to_linear_f32_rgba();
        let mut titles = vec![(r.y, strings.color_picker_presets)];
        if recent > 0 {
            let first = geometry.cell(r, presets, 1, 0);
            titles.push((first.y - geometry.title, strings.color_picker_recent));
        }
        for (y, title) in titles {
            out.push(TextDrawCommand::styled(
                title,
                r.x,
                y + self.metrics.text_height(12.0),
                &style,
                color,
                clip.intersect(r).to_array(),
            ));
        }
    }

    fn handle_event(&mut self, event: &DomEvent, r: LayoutRect) -> EventResponse {
        let items = self.items();
        if let Some((key, _)) = key_step(event) {
            if !self.focused || items.is_empty() {
                return EventResponse::Ignored;
            }
            let columns = self.geometry(r).columns;
            let last = items.len() - 1;
            let index = self.focus_index.min(last);
            let next = match key {
                vk::ArrowLeft => index.saturating_sub(1),
                vk::ArrowRight => (index + 1).min(last),
                vk::ArrowUp => index.saturating_sub(columns),
                vk::ArrowDown => (index + columns).min(last),
                vk::Home => 0,
                vk::End => last,
                vk::Enter | vk::Space => {
                    return match items.get(index) {
                        Some(&(_, _, color)) => self.select(color),
                        None => EventResponse::Ignored,
                    };
                }
                _ => return EventResponse::Ignored,
            };
            self.focus_index = next;
            self.retained.mark(Dirty::PAINT);
            return EventResponse::Consumed;
        }
        match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                self.retained.mark(Dirty::PAINT);
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                self.retained.mark(Dirty::PAINT);
                EventResponse::Handled
            }
            DomEventKind::Click => {
                let geometry = self.geometry(r);
                let presets = self.shared.borrow().presets.len();
                let hit = items.iter().enumerate().find(|(_, (section, index, _))| {
                    geometry
                        .target(r, presets, *section, *index)
                        .contains_point(event.client_x, event.client_y)
                });
                match hit {
                    Some((n, &(_, _, color))) => {
                        self.focus_index = n;
                        self.select(color)
                    }
                    None => EventResponse::Ignored,
                }
            }
            DomEventKind::AccessibilityItem {
                target,
                activate: true,
            } => match self.ids.iter().position(|id| *id == target) {
                Some(n) => match items.get(n) {
                    Some(&(_, _, color)) => {
                        self.focus_index = n;
                        self.select(color)
                    }
                    None => EventResponse::Ignored,
                },
                None => EventResponse::Ignored,
            },
            _ => EventResponse::Ignored,
        }
    }

    fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, r)
                .with_label(self.shared.borrow().strings.color_picker_presets)
                .with_focusable(true)
                .with_focused(self.focused),
        )
    }

    fn virtual_accessibility_nodes(&self, r: LayoutRect) -> Vec<AccessibleNode> {
        let geometry = self.geometry(r);
        let presets = self.shared.borrow().presets.len();
        let current = self.shared.borrow().argb();
        let alpha = self.shared.borrow().show_alpha;
        self.items()
            .into_iter()
            .zip(self.ids.iter())
            .map(|((section, index, color), &id)| {
                let target = geometry.target(r, presets, section, index);
                AccessibleNode::new(id, AccessibilityRole::Button, target)
                    .with_finger_area(geometry.cell(r, presets, section, index), target)
                    .with_label(hex_of(color, alpha))
                    .with_selected(color == current)
            })
            .collect()
    }
}
