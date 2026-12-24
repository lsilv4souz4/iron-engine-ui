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
    /// No day of it may be chosen.
    pub(super) disabled: bool,
}

impl Md3DatePicker {
    /// Touch targets (48 dp) of the previous and next month arrows,
    /// side by side at the end of a header `header` dp tall.
    pub(super) fn nav_targets(&self, rect: LayoutRect, header: f32) -> [LayoutRect; 2] {
        let touch = self.metrics.components().touch_target;
        let y = rect.y + (header * 0.5 - touch * 0.5).max(0.0);
        let right = rect.x + rect.width - self.mode_toggle_width();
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
        let rect = LayoutRect::new(
            rect.x,
            rect.y,
            rect.width - self.mode_toggle_width(),
            rect.height,
        );
        let center =
            |glyph: &str, x: f32| (x + TextLayout::shape_styled(glyph, &nav).width * 0.5, cy);
        [
            center("◀", rect.x + rect.width - 60.0),
            center("▶", rect.x + rect.width - 32.0),
        ]
    }

    /// Room the mode button takes at the end of the header (none without it).
    fn mode_toggle_width(&self) -> f32 {
        if self.mode_toggle {
            self.metrics.components().touch_target
        } else {
            0.0
        }
    }

    /// Touch target of the mode button, at the end of the header.
    pub fn mode_toggle_bounds(&self, rect: LayoutRect) -> Option<LayoutRect> {
        self.mode_toggle.then(|| {
            let touch = self.metrics.components().touch_target;
            let header = self.header_height(rect.width);
            LayoutRect::new(
                rect.x + rect.width - touch,
                rect.y + (header * 0.5 - touch * 0.5).max(0.0),
                touch,
                touch,
            )
        })
    }

    /// The box of the typed date in the input mode.
    pub fn input_bounds(&self, rect: LayoutRect) -> LayoutRect {
        let body = self.body_rect(rect);
        LayoutRect::new(
            rect.x + 12.0,
            body.y + 8.0,
            (rect.width - 24.0).max(0.0),
            56.0_f32.min(body.height.max(0.0)),
        )
    }

    fn mode_id(&self) -> WidgetId {
        WidgetId::from_key((self.id.0, "mode"))
    }

    fn input_id(&self) -> WidgetId {
        WidgetId::from_key((self.id.0, "input"))
    }

    /// The message under the typed date: the expected format, or why the
    /// date is not allowed.
    fn typed_message(&self, strings: &UiStrings) -> Option<String> {
        self.typed_error.map(|error| match error {
            TypedDateError::Format => {
                let s = self.locale.date_separator;
                let (d, m, y) = (
                    strings.date_hint_day,
                    strings.date_hint_month,
                    strings.date_hint_year,
                );
                match self.locale.date_order {
                    DateOrder::DayMonthYear => format!("{d}{s}{m}{s}{y}"),
                    DateOrder::MonthDayYear => format!("{m}{s}{d}{s}{y}"),
                    DateOrder::YearMonthDay => format!("{y}{s}{m}{s}{d}"),
                }
            }
            TypedDateError::Limits(reason) => reason.text(strings).to_owned(),
        })
    }

    /// Events of the input mode: typing, erasing, Enter and a value set by
    /// assistive technology.
    fn handle_input_event(&mut self, event: &DomEvent) -> EventResponse {
        match &event.kind {
            DomEventKind::TextInput(text) => {
                // A short date is short: the box takes 32 characters.
                for c in text.chars().filter(|c| !c.is_control()) {
                    if self.typed.chars().count() < 32 {
                        self.typed.push(c);
                    }
                }
                self.typed_error = None;
                EventResponse::Consumed
            }
            DomEventKind::AccessibilitySetValue(text) => {
                self.typed = text.chars().take(32).collect();
                self.commit_typed();
                EventResponse::Consumed
            }
            DomEventKind::KeyDown {
                key_code: vk::Backspace,
                ..
            } => {
                self.typed.pop();
                self.typed_error = None;
                EventResponse::Consumed
            }
            DomEventKind::KeyDown {
                key_code: vk::Enter,
                ..
            } => {
                self.commit_typed();
                EventResponse::Consumed
            }
            DomEventKind::Blur => {
                self.is_focused = false;
                self.commit_typed();
                EventResponse::Handled
            }
            _ => EventResponse::Ignored,
        }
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
            (self.selected_date, self.today, self.mode, &self.typed),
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
                let today = self.today.map(|t| self.rules.month_of(t));
                (first..(first + rows * 3).min(self.year_count()))
                    .filter_map(|index| {
                        let year = self.grid_years().0 + index as i32;
                        Some(ShortcutCell {
                            bounds: self.year_bounds_in(rect, body, index)?,
                            label: self.rules.year_label(&self.locale, year),
                            selected: year == self.pending_year,
                            current: today.is_some_and(|t| t.0 == year),
                            focused: year == self.focused_year,
                            disabled: false,
                        })
                    })
                    .collect()
            }
            DatePickerView::Months => {
                let today = self.today.map(|t| self.rules.month_of(t));
                (0..self.month_count())
                    .filter_map(|index| {
                        let month = index as u8 + 1;
                        Some(ShortcutCell {
                            bounds: self.month_bounds_in(rect, body, index)?,
                            label: self
                                .locale
                                .month_name_in(self.pending_year, month)
                                .to_string(),
                            selected: self.pending_year == self.year && month == self.month,
                            current: today == Some((self.pending_year, month)),
                            focused: month == self.focused_month,
                            disabled: !self.month_enabled(month),
                        })
                    })
                    .collect()
            }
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
                    let (min, max) = self.grid_years();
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
                    let count = self.month_count() as i32;
                    let next = match key_code {
                        vk::ArrowLeft => m - 1,
                        vk::ArrowRight => m + 1,
                        vk::ArrowUp => m - 3,
                        vk::ArrowDown => m + 3,
                        vk::Home => 1,
                        vk::End => count,
                        _ => m,
                    };
                    self.focused_month = next.clamp(1, count.max(1)) as u8;
                }
                EventResponse::Consumed
            }
            DomEventKind::Wheel { .. } if years => {
                let (_, down) = event.kind.wheel_travel().unwrap_or_default();
                if down != 0.0 && rect.contains_point(event.client_x, event.client_y) {
                    let before = self.year_first_row;
                    self.year_first_row = if down > 0.0 {
                        before + 1
                    } else {
                        before.saturating_sub(1)
                    };
                    self.clamp_year_scroll();
                    // At an edge the wheel goes on to the page.
                    if self.year_first_row != before {
                        return EventResponse::Consumed;
                    }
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
                        self.choose_year(self.grid_years().0 + index as i32);
                    }
                } else if let Some(index) = (0..self.month_count())
                    .find(|&i| self.month_bounds_in(rect, body, i).is_some_and(hit))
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
        // The mode button: "type the date" or "back to the calendar".
        let strings = UiStrings::of(self.locale.language);
        let mode_node = self.mode_toggle_bounds(rect).map(|bounds| {
            AccessibleNode::new(self.mode_id(), AccessibilityRole::Button, bounds)
                .within(rect)
                .with_label(if self.mode == DatePickerMode::Calendar {
                    strings.date_input_mode
                } else {
                    strings.date_calendar_mode
                })
                .with_focusable(!self.disabled)
        });
        if self.mode == DatePickerMode::Input {
            let mut input = AccessibleNode::new(
                self.input_id(),
                AccessibilityRole::TextField,
                self.input_bounds(rect).intersect(rect),
            )
            .with_label(self.locale.picker_label.clone())
            .with_value(self.typed.clone())
            .with_description(self.typed_message(strings))
            .with_focusable(!self.disabled);
            input.is_invalid = self.typed_error.is_some();
            return [Some(title), mode_node, Some(input)]
                .into_iter()
                .flatten()
                .collect();
        }
        match self.view {
            DatePickerView::Days => {}
            DatePickerView::Years => {
                let full_body = self.body_rect_at(rect, header);
                let body = full_body.intersect(rect);
                let mut nodes = vec![title];
                nodes.extend(mode_node);
                // Only the years on screen. The others were exposed
                // (201 nodes) and marked disabled, which they are not; the
                // focused year is kept visible by `ensure_year_visible`.
                for index in 0..self.year_count() {
                    let id = self.year_id(index);
                    let year = self.grid_years().0 + index as i32;
                    let bounds = self
                        .year_bounds_in(rect, full_body, index)
                        .unwrap_or_default()
                        .intersect(body);
                    if bounds.width <= 0.0 || bounds.height <= 0.0 {
                        continue;
                    }
                    let mut node = AccessibleNode::new(id, AccessibilityRole::Button, bounds)
                        .with_label(self.rules.year_label(&self.locale, year))
                        .with_focusable(true);
                    node.selected = Some(year == self.pending_year);
                    nodes.push(node);
                }
                return nodes;
            }
            DatePickerView::Months => {
                let body = self.body_rect_at(rect, header);
                let mut nodes = vec![title];
                nodes.extend(mode_node);
                for index in 0..self.month_count() {
                    let id = self.month_id(index);
                    let month = index as u8 + 1;
                    // Clipped by the body (under the header), as painted.
                    let bounds = self
                        .month_bounds_in(rect, body, index)
                        .unwrap_or_default()
                        .intersect(body.intersect(rect));
                    let enabled = self.month_enabled(month);
                    let mut node = AccessibleNode::new(id, AccessibilityRole::Button, bounds)
                        .with_label(
                            self.locale
                                .month_name_in(self.pending_year, month)
                                .to_string(),
                        )
                        .with_focusable(enabled)
                        .with_disabled(!enabled);
                    node.selected = Some(self.pending_year == self.year && month == self.month);
                    nodes.push(node);
                }
                return nodes;
            }
        }
        let grid = self.get_month_grid();
        let grid_y = header + self.metrics.text_height(30.0);
        let days: Vec<_> = grid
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
                    .with_focusable(self.rules.allows(date));
                node.selected = Some(self.selected_date == Some(date));
                // A day that cannot be chosen is reported disabled.
                node.is_disabled =
                    bounds.width <= 0.0 || bounds.height <= 0.0 || !self.rules.allows(date);
                Some(node)
            })
            .collect();
        // Reading order: the header (title, arrows, mode), the weekdays, the
        // days.
        let mut nodes = vec![title];
        let [prev, next] = self.nav_targets(rect, header);
        for (index, label, bounds, forward) in [
            (42, self.locale.previous_month_label.as_str(), prev, false),
            (43, self.locale.next_month_label.as_str(), next, true),
        ] {
            let Some(&cell_id) = self.cell_ids.get(index) else {
                continue;
            };
            // An arrow at the earliest or latest month is disabled.
            let enabled = self.can_step_month(forward);
            nodes.push(
                AccessibleNode::new(cell_id, AccessibilityRole::Button, bounds)
                    .within(rect)
                    .with_label(label)
                    .with_focusable(enabled)
                    .with_disabled(!enabled),
            );
        }
        nodes.extend(mode_node);
        // The weekday header row, one
        // column header per day in the locale's order, named by the
        // whole day, not the drawn initial.
        let margin = self.grid_margin(rect.width);
        let cell_w = ((rect.width - 2.0 * margin) / 7.0).max(0.0);
        for column in 0..7usize {
            let Some(name) = self
                .locale
                .weekday_names
                .get((column + self.locale.first_weekday as usize) % 7)
            else {
                continue;
            };
            let bounds = LayoutRect::new(
                rect.x + margin + self.visual_column(column) as f32 * cell_w,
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
        nodes.extend(days);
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
        if self.is_focused && self.mode == DatePickerMode::Input {
            node.active_descendant = Some(self.input_id());
        } else if self.is_focused && self.view == DatePickerView::Years {
            node.active_descendant = usize::try_from(self.focused_year - self.grid_years().0)
                .ok()
                .map(|i| self.year_id(i));
        } else if self.is_focused && self.view == DatePickerView::Months {
            node.active_descendant =
                Some(self.month_id(usize::from(self.focused_month.max(1)) - 1));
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
        if self
            .cells_fade
            .sync(md3_design::app_style::StyleSlot::DateCell, &self.style, ctx)
        {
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

        if self.mode == DatePickerMode::Input {
            // The typed date: a box in the theme's text field style, its
            // border in the error color while the text is not taken and in
            // the primary color while it has the focus.
            let input = self.input_bounds(rect);
            let mut field = theme.slot(md3_design::app_style::StyleSlot::TextField, input.height);
            let width = field.border.map_or(1.0, |(_, w)| w);
            if self.typed_error.is_some() {
                field.border = Some((s.error, width.max(2.0)));
            } else if self.is_focused {
                field.border = Some((s.primary, width.max(2.0)));
            }
            instances.push(iron_controls::widget_kit::style::paint_surface(
                theme, &field, input, clip, 1.0,
            ));
            return;
        }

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
        let margin = self.grid_margin(rect.width);
        let cell_w = (rect.width - 2.0 * margin) / 7.0;
        let cell_h = self.cell_height();
        let grid_y = rect.y + self.grid_y(rect.width);
        let focused = self.focused_date();

        for (idx, cell) in grid.cells.iter().enumerate() {
            let row = idx / 7;
            let col = self.visual_column(idx % 7);
            let cx = rect.x + margin + (col as f32 * cell_w);
            let cy = grid_y + (row as f32 * cell_h);

            let is_selected = self
                .selected_date
                .as_ref()
                .map(|sd| sd.year == cell.year && sd.month == cell.month && sd.day == cell.day)
                .unwrap_or(false);

            let dot = Self::day_indicator(LayoutRect::new(cx, cy, cell_w, cell_h));
            let round = [dot.width * 0.5; 4];
            let mix = self.day_mix(theme, idx, *cell, dot.height);
            // A day that cannot be chosen paints the disabled state.
            let cell_disabled = self.disabled || !self.rules.allows(*cell);
            if !mix.is_empty() || !self.style.rest_is_empty() {
                // The instance style and the state style go over what the
                // cell paints: the selected day its disc, today its outline,
                // the others nothing.
                let slot_kind = md3_design::app_style::StyleSlot::DateCell;
                let mut own = iron_controls::widget_kit::style::OwnLook::flat(
                    if is_selected {
                        s.primary
                    } else {
                        md3_design::color::Argb::TRANSPARENT
                    },
                    round,
                    md3_design::color::Argb::TRANSPARENT,
                );
                own.border =
                    (!is_selected && self.today == Some(*cell)).then_some((s.primary, 1.0));
                let look = own.styled(
                    theme,
                    slot_kind,
                    &self.style,
                    iron_controls::widget_kit::style::VariantMode::of(cell_disabled, is_selected),
                    dot.height,
                    &mix,
                );
                let mut slot = theme.slot(slot_kind, dot.height);
                slot.fill = look.fill;
                slot.border = look.border;
                slot.elevation = look.elevation;
                let [top_left, top_right, bottom_right, bottom_left] = look.radii;
                slot.radii = md3_design::tokens::CornerRadius4 {
                    top_left,
                    top_right,
                    bottom_right,
                    bottom_left,
                };
                let mut disc =
                    iron_controls::widget_kit::style::paint_surface(theme, &slot, dot, clip, 1.0);
                if is_selected && !look.is_raised() {
                    disc.shadow_data = [1.0, 2.0, 0.0, 0.12];
                }
                instances.push(disc);
            } else if is_selected {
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
        // The mode button: a pencil to type, a calendar to pick.
        if let Some(button) = self.mode_toggle_bounds(rect) {
            let size = 24.0;
            text_commands.push(TextDrawCommand::icon(
                if self.mode == DatePickerMode::Calendar {
                    md3_icons::Md3IconPaths::EDIT
                } else {
                    md3_icons::Md3IconPaths::CALENDAR_TODAY
                },
                button.x + (button.width - size) * 0.5,
                button.y + (button.height - size) * 0.5,
                size as u32,
                s.on_surface_variant.to_linear_f32_rgba(),
                clip.intersect(rect).to_array(),
            ));
        }
        if self.mode == DatePickerMode::Input {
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
            let input = self.input_bounds(rect);
            let body = self.metrics.type_style(TypeRole::BodyLarge);
            let small = self.metrics.type_style(TypeRole::BodySmall);
            let strings = UiStrings::of_theme(theme);
            // The label sits on the top border, the text in the middle.
            text_commands.push(TextDrawCommand::styled(
                self.locale.picker_label.clone(),
                input.x + 12.0,
                input.y + baseline_offset(small.size) + 2.0,
                &small,
                if self.typed_error.is_some() {
                    s.error
                } else {
                    s.on_surface_variant
                }
                .to_linear_f32_rgba(),
                clip.intersect(rect).to_array(),
            ));
            text_commands.push(TextDrawCommand::styled(
                self.typed.clone(),
                input.x + 16.0,
                input.y + input.height * 0.5 + baseline_offset(body.size),
                &body,
                s.on_surface.to_linear_f32_rgba(),
                clip.intersect(input).to_array(),
            ));
            if let Some(message) = self.typed_message(strings) {
                text_commands.push(TextDrawCommand::styled(
                    message,
                    input.x + 16.0,
                    input.y
                        + input.height
                        + 4.0
                        + small.line_height * 0.5
                        + baseline_offset(small.size),
                    &small,
                    s.error.to_linear_f32_rgba(),
                    clip.intersect(rect).to_array(),
                ));
            }
            return;
        }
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
                let color = if cell.disabled {
                    iron_controls::widget_kit::expressive_support::disabled_content_with(
                        s.on_surface,
                        &theme.state_layers(),
                    )
                } else if cell.selected {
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
        for (path, (cx, cy), forward) in [(ARROW_LEFT, prev, false), (ARROW_RIGHT, next, true)] {
            // An arrow at the earliest or latest month is disabled.
            let color = if self.can_step_month(forward) {
                s.primary
            } else {
                iron_controls::widget_kit::expressive_support::disabled_content_with(
                    s.on_surface,
                    &theme.state_layers(),
                )
            };
            text_commands.push(TextDrawCommand::icon(
                path,
                cx - ARROW_ICON_DP * 0.5,
                cy - ARROW_ICON_DP * 0.5,
                ARROW_ICON_DP as u32,
                color.to_linear_f32_rgba(),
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
        let margin = self.grid_margin(rect.width);
        let cell_w = (rect.width - 2.0 * margin) / 7.0;
        let weekday = self.metrics.type_style(TypeRole::BodyLarge);
        for (column, d) in days.iter().enumerate() {
            let i = self.visual_column(column);
            let cx = rect.x + margin + (i as f32 + 0.5) * cell_w
                - TextLayout::shape_styled(d, &weekday).width * 0.5;
            text_commands.push(TextDrawCommand::styled(
                d.to_string(),
                cx,
                rect.y + header_height + self.metrics.text_height(14.0),
                &weekday,
                s.on_surface_variant.to_linear_f32_rgba(),
                clip.intersect(LayoutRect::new(
                    rect.x + margin + i as f32 * cell_w,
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
            // The day of the month in the calendar system.
            let number = self.rules.day_of(*cell).to_string();
            let cx = rect.x + margin + (col as f32 + 0.5) * cell_w
                - TextLayout::shape_styled(&number, &day).width * 0.5;
            let cy = grid_y + (row as f32 + 0.5) * cell_h + baseline_offset(day.size);

            let is_selected = self
                .selected_date
                .as_ref()
                .map(|sd| sd.year == cell.year && sd.month == cell.month && sd.day == cell.day)
                .unwrap_or(false);

            let color = if !self.rules.allows(*cell) {
                iron_controls::widget_kit::expressive_support::disabled_content_with(
                    s.on_surface,
                    &theme.state_layers(),
                )
            } else if is_selected {
                s.on_primary
            } else if grid.is_current_month.get(idx).copied().unwrap_or(false) {
                s.on_surface
            } else {
                s.on_surface_variant
            };
            let color = self
                .day_mix(theme, idx, *cell, cell_h)
                .content(color)
                .to_linear_f32_rgba();

            text_commands.push(TextDrawCommand::styled(
                number,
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

    fn tick(&mut self, dt: f32) -> bool {
        let mut changed = Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        let hot = if self.cells_fade.is_styled() {
            self.hot_day()
        } else {
            None
        };
        changed |= self.cells_fade.tick(|| hot, dt);
        if changed {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        changed
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.cells_fade.set_reduced_motion(reduced);
    }

    fn ime_caret_area(&self, rect: LayoutRect) -> Option<LayoutRect> {
        // Only the input mode takes text.
        (self.mode == DatePickerMode::Input && self.is_focused && !self.disabled).then(|| {
            let input = self.input_bounds(rect);
            let body = self.metrics.type_style(TypeRole::BodyLarge);
            let x = input.x + 16.0 + TextLayout::shape_styled(&self.typed, &body).width;
            LayoutRect::new(x, input.y + 12.0, 1.0, (input.height - 24.0).max(1.0))
        })
    }

    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        use iron_engine_core::core::text_input::{KeyboardKind, TextInputTraits};
        (self.mode == DatePickerMode::Input).then(|| TextInputTraits {
            keyboard: KeyboardKind::Decimal,
            ..TextInputTraits::new()
        })
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.disabled {
            self.hover_cell = None;
            return EventResponse::Ignored;
        }
        match event.kind {
            DomEventKind::PointerMove { .. } => {
                // Read only by the state style of the day cells.
                self.hover_cell = (self.view == DatePickerView::Days
                    && self.mode == DatePickerMode::Calendar
                    && self.cells_fade.is_styled())
                .then(|| self.day_index_at(rect, event.client_x, event.client_y))
                .flatten();
            }
            DomEventKind::PointerLeave | DomEventKind::PointerCancel => self.hover_cell = None,
            _ => {}
        }
        // View, focus, selection and displayed month are all painted.
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        // The mode button, by pointer or by assistive technology.
        let on_mode = match event.kind {
            DomEventKind::Click => self
                .mode_toggle_bounds(rect)
                .is_some_and(|b| b.contains_point(event.client_x, event.client_y)),
            DomEventKind::AccessibilityItem {
                target,
                activate: true,
            } => self.mode_toggle && target == self.mode_id(),
            _ => false,
        };
        if on_mode {
            self.is_focused = true;
            if self.mode == DatePickerMode::Input {
                // Leaving the typing takes a valid typed date as Enter does
                // (reported when it changes); an invalid text is dropped
                // with the mode, and the selected date stays.
                self.commit_typed();
            }
            self.set_mode(match self.mode {
                DatePickerMode::Calendar => DatePickerMode::Input,
                DatePickerMode::Input => DatePickerMode::Calendar,
            });
            return EventResponse::Consumed;
        }
        if self.mode == DatePickerMode::Input {
            if let DomEventKind::Focus = event.kind {
                self.is_focused = true;
                return EventResponse::Handled;
            }
            if let DomEventKind::AccessibilityItem { target, .. } = event.kind {
                if target == self.input_id() {
                    self.is_focused = true;
                    return EventResponse::Consumed;
                }
            }
            return self.handle_input_event(event);
        }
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
                let Some(index) = (0..self.year_count()).find(|i| self.year_id(*i) == target)
                else {
                    return EventResponse::Ignored;
                };
                self.is_focused = true;
                let year = self.grid_years().0 + index as i32;
                if activate {
                    self.choose_year(year);
                } else {
                    self.focused_year = year;
                    self.ensure_year_visible();
                }
                return EventResponse::Consumed;
            }
            if self.view == DatePickerView::Months {
                let Some(index) = (0..self.month_count()).find(|i| self.month_id(*i) == target)
                else {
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
                    // A day that cannot be chosen is not selected.
                    self.select(*cell);
                }
            } else if let Some(cell) = self.get_month_grid().cells.get(index) {
                // Focus from the screen reader moves the keyboard focus.
                self.focused_date = Some(*cell);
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
                let d = self.focused_date();
                if matches!(key_code, vk::Enter | vk::Space) {
                    self.select(d);
                    return EventResponse::Consumed;
                }
                let calendar = self.rules.calendar;
                let (target, step) = if matches!(key_code, vk::PageUp | vk::PageDown) {
                    // Page Up/Down: previous/next month; with Shift, year;
                    // in the months and years of the calendar system.
                    let forward = key_code == vk::PageDown;
                    let delta = if forward { 1 } else { -1 };
                    let target = if shift {
                        calendar.add_years(d, delta)
                    } else {
                        calendar.add_months(d, delta)
                    };
                    (target, delta)
                } else {
                    // Home/End: first/last day of the focused week (grid row).
                    let column = self
                        .get_month_grid()
                        .cells
                        .iter()
                        .position(|c| *c == d)
                        .map_or(0, |i| (i % 7) as i64);
                    // Left/Right move to the day drawn on that side
                    // (the next day is on the left in RTL).
                    let forward = if self.rtl { -1 } else { 1 };
                    let delta: i64 = match key_code {
                        vk::ArrowLeft => -forward,
                        vk::ArrowRight => forward,
                        vk::ArrowUp => -7,
                        vk::ArrowDown => 7,
                        vk::Home => -column,
                        vk::End => 6 - column,
                        _ => 0,
                    };
                    (d.add_days(delta), delta.signum())
                };
                // An unavailable day is skipped: the next allowed one in
                // the direction of the move, inside the bounds.
                if let Some(next) = self.rules.seek(target, step) {
                    self.set_focused_date(next);
                }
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
                let margin = self.grid_margin(rect.width);
                let cell_w = (rect.width - 2.0 * margin) / 7.0;
                let cell_h = self.cell_height();
                let grid_y = rect.y + self.grid_y(rect.width);

                if cell_w > 0.0
                    && LayoutRect::new(
                        rect.x + margin,
                        grid_y,
                        (rect.width - 2.0 * margin).max(0.0),
                        6.0 * cell_h,
                    )
                    .contains_point(event.client_x, event.client_y)
                {
                    let col = ((event.client_x - (rect.x + margin)) / cell_w) as usize;
                    let row = ((event.client_y - grid_y) / cell_h) as usize;
                    if col < 7 && row < 6 {
                        let idx = row * 7 + self.visual_column(col);
                        if let Some(cell) = grid.cells.get(idx) {
                            // A day that cannot be chosen is not selected.
                            self.select(*cell);
                            return EventResponse::Consumed;
                        }
                    }
                }
            }
        }
        EventResponse::Ignored
    }
}
