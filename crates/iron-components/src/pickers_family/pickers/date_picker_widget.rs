//! Widget implementation of `Md3DatePicker`.

use super::*;
use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::keyboard::vk;

/// Month/year selector: `LabelLarge`, per the MD3 date picker.
pub(super) fn header_style(metrics: &UiMetrics) -> TypeStyle {
    metrics.type_style(TypeRole::LabelLarge)
}

pub(super) fn header_lines(style: &TypeStyle, title: &str, width: f32) -> Vec<String> {
    wrap_lines_weighted(title, style.size, style.weight, (width - 110.0).max(1.0))
}

pub(super) fn date_header_height(metrics: &UiMetrics, lines: usize) -> f32 {
    metrics
        .row_height(40.0, 24.0, 8.0)
        .max(lines as f32 * header_style(metrics).line_height + 16.0)
}

/// Previous/next month arrows, drawn as icons (the text glyphs
/// "◀"/"▶" may be missing from the font, like ▾ before them).
const ARROW_LEFT: &str = "M14 7l-5 5 5 5z";
const ARROW_RIGHT: &str = "M10 17l5-5-5-5z";
/// Size of the drawn arrow icons.
const ARROW_ICON_DP: f32 = 24.0;

/// Cell of the year or month grid, for drawing.
pub(super) struct ShortcutCell {
    pub(super) bounds: LayoutRect,
    pub(super) label: String,
    pub(super) selected: bool,
    pub(super) current: bool,
    pub(super) focused: bool,
}

impl Md3DatePicker {
    /// Touch targets (48 dp) of the previous and next month arrows,
    /// side by side at the end of a header `header` dp tall.
    pub(super) fn nav_targets(&self, rect: LayoutRect, header: f32) -> [LayoutRect; 2] {
        let touch = self.metrics.components().touch_target;
        let y = rect.y + (header * 0.5 - touch * 0.5).max(0.0);
        let right = rect.x + rect.width;
        [
            LayoutRect::new(right - 2.0 * touch, y, touch, touch),
            LayoutRect::new(right - touch, y, touch, touch),
        ]
    }

    /// Centers of the drawn arrows: where the "◀"/"▶" glyphs were, so the
    /// arrows do not move.
    fn nav_arrow_centers(&self, rect: LayoutRect, header: f32) -> [(f32, f32); 2] {
        let nav = self.metrics.type_style(TypeRole::LabelLarge);
        let cy = rect.y + header * 0.5;
        let center =
            |glyph: &str, x: f32| (x + TextLayout::shape_styled(glyph, &nav).width * 0.5, cy);
        [
            center("◀", rect.x + rect.width - 60.0),
            center("▶", rect.x + rect.width - 32.0),
        ]
    }

    /// Everything the height measure reads besides the style and the metrics:
    /// both titles (year, month and locale) and the cell height.
    fn layout_key(&self) -> u64 {
        iron_engine_core::layout::layout_key(&(
            self.title(false),
            self.title(true),
            self.cell_height().to_bits(),
        ))
    }

    /// The public fields that are drawn (they change with no mark).
    fn paint_key(&self) -> u64 {
        iron_engine_core::layout::layout_key(&(
            (self.is_focused, self.year, self.month),
            (self.selected_date, self.today),
            (
                &self.locale.weekday_initials,
                self.locale.first_weekday,
                &self.locale.month_names,
                &self.locale.month_year_pattern,
            ),
        ))
    }

    /// Visible cells of the year or month grid (empty on the day grid).
    pub(super) fn shortcut_cells(&self, rect: LayoutRect) -> Vec<ShortcutCell> {
        // The body (under the header, which wraps the title) is
        // measured once for every cell.
        let body = match self.view {
            DatePickerView::Days => return Vec::new(),
            _ => self.body_rect(rect),
        };
        match self.view {
            DatePickerView::Days => Vec::new(),
            DatePickerView::Years => {
                let rows = ((body.height / self.year_row_height()).floor() as usize).max(1) + 1;
                let first = self.year_first_row * 3;
                (first..(first + rows * 3).min(self.year_count()))
                    .filter_map(|index| {
                        let year = self.year_range.0 + index as i32;
                        Some(ShortcutCell {
                            bounds: self.year_bounds_in(rect, body, index)?,
                            label: year.to_string(),
                            selected: year == self.pending_year,
                            current: self.today.is_some_and(|t| t.year == year),
                            focused: year == self.focused_year,
                        })
                    })
                    .collect()
            }
            DatePickerView::Months => (0..12usize)
                .filter_map(|index| {
                    let month = index as u8 + 1;
                    Some(ShortcutCell {
                        bounds: self.month_bounds_in(rect, body, index)?,
                        label: self.locale.month_name(month).to_string(),
                        selected: self.pending_year == self.year && month == self.month,
                        current: self
                            .today
                            .is_some_and(|t| t.year == self.pending_year && t.month == month),
                        focused: month == self.focused_month,
                    })
                })
                .collect(),
        }
    }

    /// Events of the year and month grids.
    fn handle_shortcut_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.year_visible_rows = self.visible_year_rows(rect);
        let years = self.view == DatePickerView::Years;
        match event.kind {
            DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                alt: false,
                ..
            } if matches!(key_code, vk::PageUp..=vk::ArrowDown | vk::Enter | vk::Space) => {
                if years {
                    if matches!(key_code, vk::Enter | vk::Space) {
                        self.choose_year(self.focused_year);
                        return EventResponse::Consumed;
                    }
                    let page = (self.year_visible_rows.max(1) * 3) as i32;
                    let (min, max) = self.year_range;
                    self.focused_year = match key_code {
                        vk::ArrowLeft => self.focused_year - 1,
                        vk::ArrowRight => self.focused_year + 1,
                        vk::ArrowUp => self.focused_year - 3,
                        vk::ArrowDown => self.focused_year + 3,
                        vk::PageUp => self.focused_year - page,
                        vk::PageDown => self.focused_year + page,
                        vk::Home => min,
                        _ => max,
                    }
                    .clamp(min, max);
                    self.ensure_year_visible();
                } else {
                    if matches!(key_code, vk::Enter | vk::Space) {
                        self.choose_month(self.focused_month);
                        return EventResponse::Consumed;
                    }
                    let m = i32::from(self.focused_month);
                    let next = match key_code {
                        vk::ArrowLeft => m - 1,
                        vk::ArrowRight => m + 1,
                        vk::ArrowUp => m - 3,
                        vk::ArrowDown => m + 3,
                        vk::Home => 1,
                        vk::End => 12,
                        _ => m,
                    };
                    self.focused_month = next.clamp(1, 12) as u8;
                }
                EventResponse::Consumed
            }
            DomEventKind::Wheel { delta_y, .. } if years && delta_y != 0.0 => {
                if rect.contains_point(event.client_x, event.client_y) {
                    self.year_first_row = if delta_y > 0.0 {
                        self.year_first_row + 1
                    } else {
                        self.year_first_row.saturating_sub(1)
                    };
                    self.clamp_year_scroll();
                    return EventResponse::Consumed;
                }
                EventResponse::Ignored
            }
            DomEventKind::Click if rect.contains_point(event.client_x, event.client_y) => {
                if self
                    .title_bounds(rect)
                    .contains_point(event.client_x, event.client_y)
                {
                    self.set_view(DatePickerView::Days);
                    return EventResponse::Consumed;
                }
                let body = self.body_rect(rect);
                if !body.contains_point(event.client_x, event.client_y) {
                    return EventResponse::Consumed;
                }
                let hit = |b: LayoutRect| b.contains_point(event.client_x, event.client_y);
                if years {
                    let found = (0..self.year_count())
                        .find(|&i| self.year_bounds_in(rect, body, i).is_some_and(hit));
                    if let Some(index) = found {
                        self.choose_year(self.year_range.0 + index as i32);
                    }
                } else if let Some(index) =
                    (0..12usize).find(|&i| self.month_bounds_in(rect, body, i).is_some_and(hit))
                {
                    self.choose_month(index as u8 + 1);
                }
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
}

impl Widget for Md3DatePicker {
    fn virtual_accessibility_nodes(
        &self,
        rect: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
        // The header (title and wrap) is measured once per pass.
        let header = self.header_height(rect.width);
        let mut title_bounds = self.title_bounds(rect);
        title_bounds.height = header;
        let mut title = AccessibleNode::new(
            self.title_id,
            AccessibilityRole::Button,
            title_bounds.intersect(rect),
        )
        .with_label(self.locale.year_selection_label.clone())
        .with_value(self.title(false))
        .with_focusable(true);
        title.expanded = Some(self.view != DatePickerView::Days);
        match self.view {
            DatePickerView::Days => {}
            DatePickerView::Years => {
                let full_body = self.body_rect_at(rect, header);
                let body = full_body.intersect(rect);
                let mut nodes = vec![title];
                // Only the years on screen. The others were exposed
                // (201 nodes) and marked disabled, which they are not; the
                // focused year is kept visible by `ensure_year_visible`.
                for (index, &id) in self.year_ids.iter().enumerate() {
                    let year = self.year_range.0 + index as i32;
                    let bounds = self
                        .year_bounds_in(rect, full_body, index)
                        .unwrap_or_default()
                        .intersect(body);
                    if bounds.width <= 0.0 || bounds.height <= 0.0 {
                        continue;
                    }
                    let mut node = AccessibleNode::new(id, AccessibilityRole::Button, bounds)
                        .with_label(year.to_string())
                        .with_focusable(true);
                    node.selected = Some(year == self.pending_year);
                    nodes.push(node);
                }
                return nodes;
            }
            DatePickerView::Months => {
                let body = self.body_rect_at(rect, header);
                let mut nodes = vec![title];
                for (index, &id) in self.month_ids.iter().enumerate() {
                    let month = index as u8 + 1;
                    // Clipped by the body (under the header), as painted.
                    let bounds = self
                        .month_bounds_in(rect, body, index)
                        .unwrap_or_default()
                        .intersect(body.intersect(rect));
                    let mut node = AccessibleNode::new(id, AccessibilityRole::Button, bounds)
                        .with_label(self.locale.month_name(month).to_string())
                        .with_focusable(true);
                    node.selected = Some(self.pending_year == self.year && month == self.month);
                    nodes.push(node);
                }
                return nodes;
            }
        }
        let grid = self.get_month_grid();
        let grid_y = header + self.metrics.text_height(30.0);
        let mut nodes: Vec<_> = grid
            .cells
            .iter()
            .enumerate()
            .filter_map(|(index, cell)| {
                let cell_id = self.cell_ids.get(index).copied()?;
                let date = CalendarDate::new(cell.year, cell.month, cell.day);
                let bounds = self
                    .day_bounds_at(rect, grid_y, index)
                    .unwrap_or_default()
                    .intersect(rect);
                // The long form ("November 15, 2026"), not the
                // numeric short date the reader spells digit by digit.
                let mut node = AccessibleNode::new(cell_id, AccessibilityRole::Button, bounds)
                    .with_label(DateFormat::long(&self.locale).format(date))
                    .with_description(
                        (self.today == Some(date)).then(|| self.locale.today_label.clone()),
                    )
                    .with_focusable(true);
                node.selected = Some(self.selected_date == Some(date));
                node.is_disabled = bounds.width <= 0.0 || bounds.height <= 0.0;
                Some(node)
            })
            .collect();
        // The weekday header row, one
        // column header per day in the locale's order, named by the
        // whole day, not the drawn initial.
        let cell_w = ((rect.width - 24.0) / 7.0).max(0.0);
        for column in 0..7usize {
            let Some(name) = self
                .locale
                .weekday_names
                .get((column + self.locale.first_weekday as usize) % 7)
            else {
                continue;
            };
            let bounds = LayoutRect::new(
                rect.x + 12.0 + self.visual_column(column) as f32 * cell_w,
                rect.y + header,
                cell_w,
                self.metrics.text_height(30.0),
            )
            .intersect(rect);
            let mut node = AccessibleNode::new(
                iron_engine_core::core::widget::WidgetId::from_key((self.id.0, "weekday", column)),
                AccessibilityRole::ColumnHeader,
                bounds,
            )
            .with_label(name.clone());
            node.column_index = Some(column);
            nodes.push(node);
        }
        let [prev, next] = self.nav_targets(rect, header);
        for (index, label, bounds) in [
            (42, self.locale.previous_month_label.as_str(), prev),
            (43, self.locale.next_month_label.as_str(), next),
        ] {
            let Some(&cell_id) = self.cell_ids.get(index) else {
                continue;
            };
            nodes.push(
                AccessibleNode::new(cell_id, AccessibilityRole::Button, bounds)
                    .within(rect)
                    .with_label(label)
                    .with_focusable(true),
            );
        }
        nodes.push(title);
        nodes
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // `render` paints the focus ring around the focused date cell.
        iron_engine_core::core::widget::FocusRing::Own
    }
    fn accessibility_node(
        &self,
        r: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Group, r)
            .with_label(self.locale.picker_label.clone())
            // The long form, as the day cells' labels.
            .with_value(
                self.selected_date
                    .map_or_else(String::new, |d| DateFormat::long(&self.locale).format(d)),
            )
            .with_focusable(!self.disabled)
            .with_focused(self.is_focused)
            .with_disabled(self.disabled);
        // The focused date is the active descendant while focused.
        if self.is_focused && self.view == DatePickerView::Years {
            node.active_descendant = usize::try_from(self.focused_year - self.year_range.0)
                .ok()
                .and_then(|i| self.year_ids.get(i).copied());
        } else if self.is_focused && self.view == DatePickerView::Months {
            node.active_descendant = self
                .month_ids
                .get(usize::from(self.focused_month.clamp(1, 12)) - 1)
                .copied();
        } else if self.is_focused {
            let focused = self.focused_date();
            node.active_descendant = self
                .get_month_grid()
                .cells
                .iter()
                .position(|c| *c == focused)
                .and_then(|i| self.cell_ids.get(i).copied());
        }
        Some(node)
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    /// The year, month, locale and today are public fields: the keys are
    /// checked too (the paint key as well, so a direct write repaints).
    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
            && self.keyed.get() == self.layout_key()
            && self.painted.matches(self.paint_key())
    }

    /// Only the disabled source can start work on its own: while it has a change
    /// waiting, `tick` applies it.
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick()
            && self.disabled_bind.as_ref().is_none_or(|b| !b.has_pending())
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        // A public field written since the last layout is a repaint
        // (the paint is retained; it was painted again on every frame).
        if self.painted.note(self.paint_key()) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        // The measurement captures only metrics and titles, not the whole widget
        // (callback + 44 IDs).
        let metrics = self.metrics;
        let (full, short) = (self.title(false), self.title(true));
        let cell_height = self.cell_height();
        let mut style = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
        // Seven 48 dp columns and the 12 dp margins.
        self.max_width.apply(&mut style);
        style.flex_shrink = 0.0;
        let key = self.layout_key();
        self.keyed.set(key);
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_height_measured_node(&style, ctx, move |width| {
                let title = if width < 300.0 { &short } else { &full };
                let lines = header_lines(&header_style(&metrics), title, width).len();
                let grid_y = date_header_height(&metrics, lines) + metrics.text_height(30.0);
                (grid_y + 6.0 * cell_height + 20.0).max(320.0)
            })
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let look = theme.slot(md3_design::app_style::StyleSlot::DatePicker, rect.height);
        instances.push(iron_controls::widget_kit::style::paint_surface(
            theme, &look, rect, clip, 1.0,
        ));

        if self.view != DatePickerView::Days {
            let body = clip.intersect(self.body_rect(rect));
            for cell in self.shortcut_cells(rect) {
                let pill = LayoutRect::new(
                    cell.bounds.x + 6.0,
                    cell.bounds.y + 6.0,
                    (cell.bounds.width - 12.0).max(0.0),
                    (cell.bounds.height - 12.0).max(0.0),
                );
                let radius = pill.height * 0.5;
                if cell.selected {
                    instances.push(GpuPrimitiveInstance {
                        bounds: pill.to_array(),
                        clip_bounds: body.to_array(),
                        corner_radii: [radius; 4],
                        bg_color: s.primary.to_linear_f32_rgba(),
                        ..Default::default()
                    });
                } else if cell.current {
                    instances.push(GpuPrimitiveInstance {
                        bounds: pill.to_array(),
                        clip_bounds: body.to_array(),
                        corner_radii: [radius; 4],
                        border_color: s.primary.to_linear_f32_rgba(),
                        notch_data: [0.0, 0.0, 1.0, 0.0],
                        ..Default::default()
                    });
                }
                // Focus-visible.
                if self.is_focused
                    && cell.focused
                    && iron_engine_core::core::interaction::focus_visible()
                {
                    instances.push(GpuPrimitiveInstance {
                        bounds: [
                            pill.x - 2.0,
                            pill.y - 2.0,
                            pill.width + 4.0,
                            pill.height + 4.0,
                        ],
                        clip_bounds: body.to_array(),
                        corner_radii: [md3_design::shape::ShapeTokens::concentric(radius, -2.0); 4],
                        border_color: s.secondary.to_linear_f32_rgba(),
                        notch_data: [0.0, 0.0, 2.0, 0.0],
                        ..Default::default()
                    });
                }
            }
            return;
        }

        // 42 cells grid
        let grid = self.get_month_grid();
        let cell_w = (rect.width - 24.0) / 7.0;
        let cell_h = self.cell_height();
        let grid_y = rect.y + self.grid_y(rect.width);
        let focused = self.focused_date();

        for (idx, cell) in grid.cells.iter().enumerate() {
            let row = idx / 7;
            let col = self.visual_column(idx % 7);
            let cx = rect.x + 12.0 + (col as f32 * cell_w);
            let cy = grid_y + (row as f32 * cell_h);

            let is_selected = self
                .selected_date
                .as_ref()
                .map(|sd| sd.year == cell.year && sd.month == cell.month && sd.day == cell.day)
                .unwrap_or(false);

            let dot = Self::day_indicator(LayoutRect::new(cx, cy, cell_w, cell_h));
            let round = [dot.width * 0.5; 4];
            if is_selected {
                instances.push(GpuPrimitiveInstance {
                    bounds: dot.to_array(),
                    clip_bounds: clip.to_array(),
                    corner_radii: round,
                    bg_color: s.primary.to_linear_f32_rgba(),
                    state_color: [0.0; 4],
                    border_color: [0.0; 4],
                    ripple_data: [0.0; 4],
                    shadow_data: [1.0, 2.0, 0.0, 0.12],
                    shadow_key: [0.0; 4],
                    notch_data: [0.0; 4],
                });
            } else if self.today == Some(*cell) {
                // Injected "Today": 1 dp primary outline, as in MD3.
                instances.push(GpuPrimitiveInstance {
                    bounds: dot.to_array(),
                    clip_bounds: clip.to_array(),
                    corner_radii: round,
                    border_color: s.primary.to_linear_f32_rgba(),
                    notch_data: [0.0, 0.0, 1.0, 0.0],
                    ..Default::default()
                });
            }
            // Keyboard focus ring on the focused date.
            // Focus-visible.
            if self.is_focused
                && *cell == focused
                && iron_engine_core::core::interaction::focus_visible()
            {
                instances.push(GpuPrimitiveInstance {
                    bounds: [dot.x - 2.0, dot.y - 2.0, dot.width + 4.0, dot.height + 4.0],
                    clip_bounds: clip.to_array(),
                    corner_radii: [md3_design::shape::ShapeTokens::concentric(
                        dot.width * 0.5,
                        -2.0,
                    ); 4],
                    border_color: s.secondary.to_linear_f32_rgba(),
                    notch_data: [0.0, 0.0, 2.0, 0.0],
                    ..Default::default()
                });
            }
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let header = header_style(&self.metrics);
        // The title is wrapped once per pass, and its height comes
        // from the same lines.
        let lines = self.header(rect.width);
        let header_height = date_header_height(&self.metrics, lines.len());
        if let Some(last) = lines.last() {
            // Arrow showing that the title opens the year grid.
            let i = lines.len() - 1;
            // Drawn icon (the text font may lack ▾/▴).
            let size = 20.0;
            text_commands.push(TextDrawCommand::icon(
                if self.view == DatePickerView::Days {
                    md3_icons::Md3IconPaths::ARROW_DROP_DOWN
                } else {
                    md3_icons::Md3IconPaths::ARROW_DROP_UP
                },
                rect.x + 22.0 + TextLayout::shape_styled(last, &header).width,
                rect.y + 8.0 + (i as f32 + 0.5) * header.line_height - size * 0.5,
                size as u32,
                s.on_surface_variant.to_linear_f32_rgba(),
                clip.intersect(rect).to_array(),
            ));
        }
        if self.view != DatePickerView::Days {
            for (i, line) in lines.iter().enumerate() {
                text_commands.push(TextDrawCommand::styled(
                    line,
                    rect.x + 20.0,
                    rect.y
                        + 8.0
                        + (i as f32 + 0.5) * header.line_height
                        + baseline_offset(header.size),
                    &header,
                    s.on_surface.to_linear_f32_rgba(),
                    clip.intersect(self.title_bounds(rect)).to_array(),
                ));
            }
            let style = self.metrics.type_style(TypeRole::BodyLarge);
            let body = clip.intersect(self.body_rect(rect));
            for cell in self.shortcut_cells(rect) {
                let mut label = cell.label;
                if TextLayout::shape_styled(&label, &style).width > cell.bounds.width - 16.0 {
                    label = label.chars().take(3).collect();
                }
                let width = TextLayout::shape_styled(&label, &style).width;
                let color = if cell.selected {
                    s.on_primary
                } else if cell.current {
                    s.primary
                } else {
                    s.on_surface_variant
                };
                text_commands.push(TextDrawCommand::styled(
                    label,
                    cell.bounds.x + (cell.bounds.width - width) * 0.5,
                    cell.bounds.y + cell.bounds.height * 0.5 + baseline_offset(style.size),
                    &style,
                    color.to_linear_f32_rgba(),
                    body.intersect(cell.bounds).to_array(),
                ));
            }
            return;
        }
        for (i, line) in lines.iter().enumerate() {
            text_commands.push(TextDrawCommand::styled(
                line,
                rect.x + 20.0,
                rect.y + 8.0 + (i as f32 + 0.5) * header.line_height + baseline_offset(header.size),
                &header,
                s.on_surface.to_linear_f32_rgba(),
                clip.intersect(LayoutRect::new(
                    rect.x + 12.0,
                    rect.y,
                    (rect.width - 92.0).max(0.0),
                    header_height,
                ))
                .to_array(),
            ));
        }
        // Icons (the "◀"/"▶" glyphs may be missing from the font),
        // centered where the glyphs were.
        let [prev, next] = self.nav_arrow_centers(rect, header_height);
        for (path, (cx, cy)) in [(ARROW_LEFT, prev), (ARROW_RIGHT, next)] {
            text_commands.push(TextDrawCommand::icon(
                path,
                cx - ARROW_ICON_DP * 0.5,
                cy - ARROW_ICON_DP * 0.5,
                ARROW_ICON_DP as u32,
                s.primary.to_linear_f32_rgba(),
                clip.intersect(rect).to_array(),
            ));
        }
        // Weekday initials, in the locale's order.
        let days: Vec<&str> = (0..7)
            .filter_map(|i| {
                self.locale
                    .weekday_initials
                    .get((i + self.locale.first_weekday as usize) % 7)
                    .map(|initial| initial.as_str())
            })
            .collect();
        let cell_w = (rect.width - 24.0) / 7.0;
        let weekday = self.metrics.type_style(TypeRole::BodyLarge);
        for (column, d) in days.iter().enumerate() {
            let i = self.visual_column(column);
            let cx = rect.x + 12.0 + (i as f32 + 0.5) * cell_w
                - TextLayout::shape_styled(d, &weekday).width * 0.5;
            text_commands.push(TextDrawCommand::styled(
                d.to_string(),
                cx,
                rect.y + header_height + self.metrics.text_height(14.0),
                &weekday,
                s.on_surface_variant.to_linear_f32_rgba(),
                clip.intersect(LayoutRect::new(
                    rect.x + 12.0 + i as f32 * cell_w,
                    rect.y + header_height,
                    cell_w.max(0.0),
                    self.metrics.text_height(30.0),
                ))
                .to_array(),
            ));
        }

        // Days
        let grid = self.get_month_grid();
        let cell_h = self.cell_height();
        let grid_offset = header_height + self.metrics.text_height(30.0);
        let grid_y = rect.y + grid_offset;
        let day = self.metrics.type_style(TypeRole::BodyLarge);
        for (idx, cell) in grid.cells.iter().enumerate() {
            let row = idx / 7;
            let col = self.visual_column(idx % 7);
            let cx = rect.x + 12.0 + (col as f32 + 0.5) * cell_w
                - TextLayout::shape_styled(&cell.day.to_string(), &day).width * 0.5;
            let cy = grid_y + (row as f32 + 0.5) * cell_h + baseline_offset(day.size);

            let is_selected = self
                .selected_date
                .as_ref()
                .map(|sd| sd.year == cell.year && sd.month == cell.month && sd.day == cell.day)
                .unwrap_or(false);

            let color = if is_selected {
                s.on_primary.to_linear_f32_rgba()
            } else if cell.month == self.month {
                s.on_surface.to_linear_f32_rgba()
            } else {
                s.outline_variant.to_linear_f32_rgba() // style-variant: day number color (content)
            };

            text_commands.push(TextDrawCommand::styled(
                format!("{}", cell.day),
                cx,
                cy,
                &day,
                color,
                clip.intersect(
                    self.day_bounds_at(rect, grid_offset, idx)
                        .unwrap_or_default(),
                )
                .to_array(),
            ));
        }
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.disabled_bind.as_ref(), &wake);
    }

    fn tick(&mut self, _dt: f32) -> bool {
        let changed = Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        if changed {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        changed
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.disabled {
            return EventResponse::Ignored;
        }
        // View, focus, selection and displayed month are all painted.
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        if let DomEventKind::AccessibilityItem { target, activate } = event.kind {
            if target == self.title_id {
                self.is_focused = true;
                if activate {
                    self.set_view(if self.view == DatePickerView::Days {
                        DatePickerView::Years
                    } else {
                        DatePickerView::Days
                    });
                }
                return EventResponse::Consumed;
            }
            if self.view == DatePickerView::Years {
                let Some(index) = self.year_ids.iter().position(|id| *id == target) else {
                    return EventResponse::Ignored;
                };
                self.is_focused = true;
                let year = self.year_range.0 + index as i32;
                if activate {
                    self.choose_year(year);
                } else {
                    self.focused_year = year;
                    self.ensure_year_visible();
                }
                return EventResponse::Consumed;
            }
            if self.view == DatePickerView::Months {
                let Some(index) = self.month_ids.iter().position(|id| *id == target) else {
                    return EventResponse::Ignored;
                };
                self.is_focused = true;
                if activate {
                    self.choose_month(index as u8 + 1);
                } else {
                    self.focused_month = index as u8 + 1;
                }
                return EventResponse::Consumed;
            }
            let Some(index) = self.cell_ids.iter().position(|id| *id == target) else {
                return EventResponse::Ignored;
            };
            self.is_focused = true;
            if activate {
                if index == 42 {
                    self.prev_month();
                } else if index == 43 {
                    self.next_month();
                } else if let Some(cell) = self.get_month_grid().cells.get(index) {
                    self.select(CalendarDate::new(cell.year, cell.month, cell.day));
                }
            } else if let Some(cell) = self.get_month_grid().cells.get(index) {
                // Focus from the screen reader moves the keyboard focus.
                self.focused_date = Some(CalendarDate::new(cell.year, cell.month, cell.day));
            }
            return EventResponse::Consumed;
        }
        match event.kind {
            DomEventKind::Focus => {
                self.is_focused = true;
                return EventResponse::Handled;
            }
            DomEventKind::Blur => {
                self.is_focused = false;
                return EventResponse::Handled;
            }
            // Escape closes the year/month grid without changing anything.
            DomEventKind::KeyDown {
                key_code: iron_controls::widget_kit::expressive_support::KEY_ESCAPE,
                ..
            } if self.view != DatePickerView::Days => {
                self.set_view(DatePickerView::Days);
                return EventResponse::Consumed;
            }
            _ if self.view != DatePickerView::Days => {
                return self.handle_shortcut_event(event, rect);
            }
            // Arrows, Home/End and PageUp/PageDown
            // move only the focused date; Enter/Space select it.
            DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                alt: false,
                shift,
            } if matches!(key_code, vk::PageUp..=vk::ArrowDown | vk::Enter | vk::Space) => {
                let mut d = self.focused_date();
                if matches!(key_code, vk::Enter | vk::Space) {
                    self.select(d);
                    return EventResponse::Consumed;
                }
                if matches!(key_code, vk::PageUp | vk::PageDown) {
                    // Page Up/Down: previous/next month; with Shift, year.
                    let forward = key_code == vk::PageDown;
                    if shift {
                        d.year = if forward {
                            d.year.saturating_add(1)
                        } else {
                            d.year.saturating_sub(1)
                        };
                    } else if forward {
                        if d.month == 12 {
                            d.year = d.year.saturating_add(1);
                            d.month = 1;
                        } else {
                            d.month += 1;
                        }
                    } else if d.month == 1 {
                        d.year = d.year.saturating_sub(1);
                        d.month = 12;
                    } else {
                        d.month -= 1;
                    }
                    if !(1..=9998).contains(&d.year) {
                        return EventResponse::Consumed;
                    }
                    self.set_focused_date(d);
                    return EventResponse::Consumed;
                }
                // Home/End: first/last day of the focused week (grid row).
                let column = self
                    .get_month_grid()
                    .cells
                    .iter()
                    .position(|c| *c == d)
                    .map_or(0, |i| (i % 7) as i32);
                // Left/Right move to the day drawn on that side
                // (the next day is on the left in RTL).
                let forward = if self.rtl { -1 } else { 1 };
                let delta: i32 = match key_code {
                    vk::ArrowLeft => -forward,
                    vk::ArrowRight => forward,
                    vk::ArrowUp => -7,
                    vk::ArrowDown => 7,
                    vk::Home => -column,
                    vk::End => 6 - column,
                    _ => 0,
                };
                // The day arithmetic of `CalendarDate`, kept within
                // the picker's years.
                self.set_focused_date(d.add_days(i64::from(delta)).clamp(FIRST_DATE, LAST_DATE));
                return EventResponse::Consumed;
            }
            _ => {}
        }
        if let DomEventKind::Click = event.kind {
            if rect.contains_point(event.client_x, event.client_y) {
                // Title: opens the year grid.
                if self
                    .title_bounds(rect)
                    .contains_point(event.client_x, event.client_y)
                {
                    self.year_visible_rows = self.visible_year_rows(rect);
                    self.set_view(DatePickerView::Years);
                    return EventResponse::Consumed;
                }
                // Previous / next month: 48 dp touch targets.
                let [prev, next] = self.nav_targets(rect, self.header_height(rect.width));
                if prev.contains_point(event.client_x, event.client_y) {
                    self.prev_month();
                    return EventResponse::Consumed;
                }
                if next.contains_point(event.client_x, event.client_y) {
                    self.next_month();
                    return EventResponse::Consumed;
                }

                // Check 42 grid cells
                let grid = self.get_month_grid();
                let cell_w = (rect.width - 24.0) / 7.0;
                let cell_h = self.cell_height();
                let grid_y = rect.y + self.grid_y(rect.width);

                if cell_w > 0.0
                    && LayoutRect::new(
                        rect.x + 12.0,
                        grid_y,
                        (rect.width - 24.0).max(0.0),
                        6.0 * cell_h,
                    )
                    .contains_point(event.client_x, event.client_y)
                {
                    let col = ((event.client_x - (rect.x + 12.0)) / cell_w) as usize;
                    let row = ((event.client_y - grid_y) / cell_h) as usize;
                    if col < 7 && row < 6 {
                        let idx = row * 7 + self.visual_column(col);
                        if let Some(cell) = grid.cells.get(idx) {
                            self.select(CalendarDate::new(cell.year, cell.month, cell.day));
                            return EventResponse::Consumed;
                        }
                    }
                }
            }
        }
        EventResponse::Ignored
    }
}
