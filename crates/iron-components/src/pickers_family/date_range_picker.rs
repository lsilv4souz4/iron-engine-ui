//! # Material 3 date range picker
//!
//! `Md3DateRangePicker` selects a range on a monthly grid: a 360 dp
//! container (`surface_container_high`, 28 dp corner), a 64 dp header with the
//! chosen range, 56 dp month navigation (48 dp arrows), weekday initials
//! and six 48 dp weeks with 40 dp days. The endpoints use
//! `primary` circles, the days between them a `secondary_container` band, and
//! today (if given via `with_today`) gets an outline. Measurements from
//! `ComponentMetrics::date_picker`; language and first day of the week come from
//! [`CalendarLocale`] as in `Md3DatePicker`, which also provides the grid.
//!
//! Selection: the first click sets the start; the second, the end (a day
//! before the start restarts the range; the same day makes a one-day
//! range); the third restarts. Days outside the displayed month are left empty.
//! Keyboard: arrows move the focused day (±1 and ±7 days, changing month when
//! needed), PageUp/PageDown change month, Home/End go to the start/end of the
//! week, Enter/Space choose. `on_range_change(start, end)` fires
//! once per user choice; `set_range` and `set_month` are
//! silent. `Group` role with `GridCell` cells (`selected`) and month
//! buttons.

use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;
use md3_design::motion::CalendarDate;
use md3_icons::Md3IconPaths;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use crate::pickers_family::pickers::{
    month_grid, CalendarLocale, DateFormat, FIRST_DATE, LAST_DATE,
};
use iron_controls::widget_kit::expressive_support::{
    centered, disabled_content_with, is_activation_key, key_code, shape, state_layer,
    styled_label_command, styled_text_width, InteractionFlags, KEY_DOWN, KEY_END, KEY_HOME,
    KEY_LEFT, KEY_PAGE_DOWN, KEY_PAGE_UP, KEY_RIGHT, KEY_UP,
};

type RangeCallback = Rc<dyn Fn(CalendarDate, Option<CalendarDate>)>;
type MonthCallback = Rc<dyn Fn(i32, u8)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hit {
    Day(usize),
    Previous,
    Next,
}

fn key_of(d: CalendarDate) -> (i32, u8, u8) {
    (d.year, d.month, d.day)
}

/// `n` days from `d`, kept within the pickers' years (1 to 9998).
fn add_days(d: CalendarDate, n: i64) -> CalendarDate {
    d.add_days(n).clamp(FIRST_DATE, LAST_DATE)
}

/// Range picker.
pub struct Md3DateRangePicker {
    /// A limit of the app, over the one of the theme.
    max_width: Option<iron_engine_core::css::MaxWidth>,
    metrics: UiMetrics,
    /// Widget identifier.
    pub id: WidgetId,
    year: i32,
    month: u8,
    start: Option<CalendarDate>,
    end: Option<CalendarDate>,
    today: Option<CalendarDate>,
    locale: CalendarLocale,
    /// `None` uses the localized default text.
    title: Option<String>,
    placeholder: Option<String>,
    strings: &'static UiStrings,
    focus_date: CalendarDate,
    focused: bool,
    disabled: bool,
    hovered: Option<Hit>,
    pressed: Option<Hit>,
    cell_ids: Vec<WidgetId>,
    previous_id: WidgetId,
    next_id: WidgetId,
    on_range_change: Option<RangeCallback>,
    on_month_change: Option<MonthCallback>,
    retained: Retained,
    /// Text direction of the last layout. In RTL the day grid and the
    /// weekday headers run from the right, and Left/Right swap.
    rtl: bool,
}

impl std::fmt::Debug for Md3DateRangePicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3DateRangePicker")
            .field("id", &self.id)
            .field("year", &self.year)
            .field("month", &self.month)
            .field("start", &self.start.map(key_of))
            .field("end", &self.end.map(key_of))
            .finish_non_exhaustive()
    }
}

impl Md3DateRangePicker {
    /// Creates the picker with the displayed month and year.
    pub fn new(year: i32, month: u8) -> Self {
        let year = year.clamp(1, 9998);
        let month = month.clamp(1, 12);
        Self {
            max_width: None,
            metrics: UiMetrics::default(),
            id: WidgetId::next(),
            year,
            month,
            start: None,
            end: None,
            today: None,
            locale: CalendarLocale::default(),
            title: None,
            placeholder: None,
            strings: UiStrings::of(Locale::default()),
            focus_date: CalendarDate::new(year, month, 1),
            focused: false,
            disabled: false,
            hovered: None,
            pressed: None,
            cell_ids: (0..42).map(|_| WidgetId::next()).collect(),
            previous_id: WidgetId::next(),
            next_id: WidgetId::next(),
            on_range_change: None,
            on_month_change: None,
            retained: Retained::new(),
            rtl: false,
        }
    }

    with_id_builder!();

    with_max_width_builder!(
        /// The widest the picker gets, in dp. The default is the
        /// width of the theme's metrics; `None` lets it take all the room
        /// its container gives.
        themed field max_width, default |this| this.sizes().width
    );

    /// Sets the calendar's language and first day of the week.
    pub fn with_locale(mut self, locale: CalendarLocale) -> Self {
        self.locale = locale;
        self
    }

    /// Changes the calendar's language and first day of the week
    /// (the range date field passes the layout context's).
    pub fn set_locale(&mut self, locale: CalendarLocale) {
        if self.locale != locale {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
            self.locale = locale;
        }
    }

    /// Month title in the locale's `month_year_pattern`, as in
    /// `Md3DatePicker::title` ("October 2026", "2026年10月").
    fn month_title(&self) -> String {
        DateFormat::month_year(&self.locale).format(CalendarDate::new(self.year, self.month, 1))
    }

    /// Sets today's date, highlighted in the calendar.
    pub fn with_today(mut self, today: CalendarDate) -> Self {
        self.today = Some(today);
        self
    }

    /// Changes today's date (`None` removes the mark), without
    /// calling callbacks.
    pub fn set_today(&mut self, today: Option<CalendarDate>) {
        if self.today != today {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
            self.today = today;
        }
    }

    /// Header title and text when nothing is selected.
    pub fn with_labels(mut self, title: impl Into<String>, placeholder: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self.placeholder = Some(placeholder.into());
        self
    }

    fn title_text(&self, strings: &UiStrings) -> &str {
        self.title.as_deref().unwrap_or(strings.select_period)
    }

    fn placeholder_text(&self, strings: &UiStrings) -> &str {
        self.placeholder
            .as_deref()
            .unwrap_or(strings.date_range_placeholder)
    }

    /// Sets the initial range, without firing callbacks.
    pub fn with_range(mut self, start: CalendarDate, end: Option<CalendarDate>) -> Self {
        self.set_range(Some(start), end);
        self
    }

    with_disabled_builder!(
        /// Sets whether the picker is disabled.
        field disabled
    );

    /// Called once for each user choice: `(start, end)`.
    pub fn with_on_range_change(
        mut self,
        callback: impl Fn(CalendarDate, Option<CalendarDate>) + 'static,
    ) -> Self {
        self.on_range_change = Some(Rc::new(callback));
        self
    }

    /// Alias of [`with_on_range_change`](Self::with_on_range_change) (naming convention).
    pub fn with_on_change(
        self,
        callback: impl Fn(CalendarDate, Option<CalendarDate>) + 'static,
    ) -> Self {
        self.with_on_range_change(callback)
    }

    /// Called when the user changes the displayed month: `(year, month)`.
    pub fn with_on_month_change(mut self, callback: impl Fn(i32, u8) + 'static) -> Self {
        self.on_month_change = Some(Rc::new(callback));
        self
    }

    /// Start of the selected range.
    pub fn start(&self) -> Option<CalendarDate> {
        self.start
    }

    /// End of the selected range.
    pub fn end(&self) -> Option<CalendarDate> {
        self.end
    }

    /// Displayed month, as `(year, month)`.
    pub fn displayed_month(&self) -> (i32, u8) {
        (self.year, self.month)
    }

    /// Date with the keyboard focus.
    pub fn focused_date(&self) -> CalendarDate {
        self.focus_date
    }

    /// Id of the previous-month button.
    pub fn previous_month_id(&self) -> WidgetId {
        self.previous_id
    }

    /// Id of the next-month button.
    pub fn next_month_id(&self) -> WidgetId {
        self.next_id
    }

    /// Changes the range without calling callbacks; the displayed month follows the start.
    pub fn set_range(&mut self, start: Option<CalendarDate>, end: Option<CalendarDate>) {
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self.start = start;
        self.end = match (start, end) {
            (Some(s), Some(e)) if key_of(e) >= key_of(s) => Some(e),
            _ => None,
        };
        if let Some(s) = self.start {
            self.year = s.year;
            self.month = s.month;
            self.focus_date = s;
        }
    }

    /// Changes the displayed month without calling callbacks.
    pub fn set_month(&mut self, year: i32, month: u8) {
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self.year = year.clamp(1, 9998);
        self.month = month.clamp(1, 12);
        self.focus_date = CalendarDate::new(self.year, self.month, 1);
    }

    fn sizes(&self) -> &md3_design::DatePickerMetrics {
        &self.metrics.components().date_picker
    }

    fn header_height(&self) -> f32 {
        self.sizes().header_height.max(
            self.metrics.type_style(TypeRole::LabelLarge).line_height
                + self.metrics.type_style(TypeRole::HeadlineSmall).line_height
                + 2.0 * self.metrics.padding(8.0),
        )
    }

    /// Total height of the picker.
    pub fn total_height(&self) -> f32 {
        let s = self.sizes();
        self.header_height() + s.nav_height + s.weekday_height + 6.0 * s.row_height + s.padding
    }

    fn grid_top(&self, rect: LayoutRect) -> f32 {
        rect.y + self.header_height() + self.sizes().nav_height + self.sizes().weekday_height
    }

    fn cell_width(&self, rect: LayoutRect) -> f32 {
        ((rect.width - 2.0 * self.sizes().padding) / 7.0).max(0.0)
    }

    /// Where grid column `column` (0 to 6, in the locale's week order)
    /// is drawn, counted from the left: reversed in RTL.
    fn visual_column(&self, column: usize) -> usize {
        if self.rtl {
            6_usize.saturating_sub(column)
        } else {
            column
        }
    }

    /// Hit area of cell `index` (0 to 41).
    pub fn day_bounds(&self, rect: LayoutRect, index: usize) -> Option<LayoutRect> {
        (index < 42).then(|| {
            let w = self.cell_width(rect);
            let row_h = self.sizes().row_height;
            LayoutRect::new(
                rect.x + self.sizes().padding + self.visual_column(index % 7) as f32 * w,
                self.grid_top(rect) + (index / 7) as f32 * row_h,
                w,
                row_h,
            )
        })
    }

    /// Rectangle of the previous-month button.
    pub fn previous_rect(&self, rect: LayoutRect) -> LayoutRect {
        let touch = self.metrics.components().touch_target;
        let y = rect.y + self.header_height() + (self.sizes().nav_height - touch) * 0.5;
        LayoutRect::new(
            rect.x + rect.width - self.sizes().padding - touch * 2.0,
            y,
            touch,
            touch,
        )
    }

    /// Rectangle of the next-month button.
    pub fn next_rect(&self, rect: LayoutRect) -> LayoutRect {
        let p = self.previous_rect(rect);
        LayoutRect::new(p.x + p.width, p.y, p.width, p.height)
    }

    /// Cells of the displayed month: `(index, date)` only for days of the month.
    /// Pure grid (without mounting an `Md3DatePicker` of 44 ids and
    /// without a `Vec`).
    fn month_cells(&self) -> impl Iterator<Item = (usize, CalendarDate)> {
        let grid = month_grid(self.year, self.month, self.locale.first_weekday);
        grid.cells
            .into_iter()
            .zip(grid.is_current_month)
            .enumerate()
            .filter(|(_, (_, current))| *current)
            .map(|(i, (date, _))| (i, date))
    }

    fn cell_index(&self, date: CalendarDate) -> Option<usize> {
        self.month_cells()
            .find(|(_, d)| key_of(*d) == key_of(date))
            .map(|(i, _)| i)
    }

    fn hit(&self, rect: LayoutRect, x: f32, y: f32) -> Option<Hit> {
        if self.previous_rect(rect).contains_point(x, y) {
            return Some(Hit::Previous);
        }
        if self.next_rect(rect).contains_point(x, y) {
            return Some(Hit::Next);
        }
        self.month_cells()
            .find(|(i, _)| {
                self.day_bounds(rect, *i)
                    .is_some_and(|r| r.contains_point(x, y))
            })
            .map(|(i, _)| Hit::Day(i))
    }

    fn in_range(&self, d: CalendarDate) -> bool {
        match (self.start, self.end) {
            (Some(s), Some(e)) => key_of(d) > key_of(s) && key_of(d) < key_of(e),
            _ => false,
        }
    }

    fn is_endpoint(&self, d: CalendarDate) -> bool {
        self.start.is_some_and(|s| key_of(s) == key_of(d))
            || self.end.is_some_and(|e| key_of(e) == key_of(d))
    }

    fn pick(&mut self, date: CalendarDate) -> EventResponse {
        self.focus_date = date;
        match (self.start, self.end) {
            (Some(s), None) if key_of(date) >= key_of(s) => self.end = Some(date),
            _ => {
                self.start = Some(date);
                self.end = None;
            }
        }
        if let (Some(cb), Some(s)) = (&self.on_range_change, self.start) {
            cb(s, self.end);
        }
        EventResponse::Consumed
    }

    fn shift_month(&mut self, delta: i32, by_user: bool) -> EventResponse {
        let index = (self.year * 12 + i32::from(self.month) - 1 + delta).clamp(12, 9998 * 12 + 11);
        self.year = index.div_euclid(12);
        self.month = (index.rem_euclid(12) + 1) as u8;
        let day = self
            .focus_date
            .day
            .min(CalendarDate::days_in_month(self.year, self.month));
        self.focus_date = CalendarDate::new(self.year, self.month, day);
        if by_user {
            if let Some(cb) = &self.on_month_change {
                cb(self.year, self.month);
            }
        }
        EventResponse::Consumed
    }

    fn move_focus_date(&mut self, days: i64) -> EventResponse {
        let next = add_days(self.focus_date, days);
        let month_changed = next.year != self.year || next.month != self.month;
        self.focus_date = next;
        if month_changed {
            self.year = next.year;
            self.month = next.month;
            if let Some(cb) = &self.on_month_change {
                cb(self.year, self.month);
            }
        }
        EventResponse::Consumed
    }

    fn range_text(&self) -> String {
        match (self.start, self.end) {
            (Some(s), Some(e)) => format!(
                "{} – {}",
                self.locale.format_date(s),
                self.locale.format_date(e)
            ),
            (Some(s), None) => format!("{} – …", self.locale.format_date(s)),
            _ => self.placeholder_text(self.strings).to_owned(),
        }
    }

    fn day_label(&self, date: CalendarDate) -> String {
        self.locale.format_date(date)
    }
}

impl Widget for Md3DateRangePicker {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }

    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick()
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        if !std::ptr::eq(self.strings, ctx.strings()) || self.metrics != ctx.ui_metrics {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.strings = ctx.strings();
        self.metrics = ctx.ui_metrics;
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let height = self.total_height();
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(height));
        self.effective_max_width().apply(&mut style);
        style.min_height = CssValue::Dp(height);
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

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let none = Argb::TRANSPARENT;
        out.push(shape(
            rect,
            clip,
            [self.sizes().corner_radius; 4],
            s.surface_container_high,
            none,
            0.0,
        ));
        let inner = clip.intersect(rect);
        let day = self.sizes().day_size;
        let off = self.disabled;
        for (nav, hit) in [
            (self.previous_rect(rect), Hit::Previous),
            (self.next_rect(rect), Hit::Next),
        ] {
            let o = InteractionFlags {
                hovered: self.hovered == Some(hit),
                pressed: self.pressed == Some(hit),
                focused: false,
            }
            .opacity_with(off, &theme.state_layers());
            if o > 0.0 {
                let mut p = shape(nav, inner, [nav.height * 0.5; 4], none, none, 0.0);
                p.state_color = state_layer(s.on_surface_variant, o);
                out.push(p);
            }
        }
        for (i, date) in self.month_cells() {
            let Some(cell) = self.day_bounds(rect, i) else {
                continue;
            };
            let circle = centered(cell, day, day);
            let selected = self.is_endpoint(date);
            if selected && self.start.is_some() && self.end.is_some() {
                let single = self.start.map(key_of) == self.end.map(key_of);
                if !single {
                    // Half band on the inner side of the range.
                    let is_start = self.start.is_some_and(|s| key_of(s) == key_of(date));
                    // The inside of the range is on the right of the
                    // start in LTR, on its left in RTL.
                    let half = if is_start != self.rtl {
                        LayoutRect::new(
                            circle.x + day * 0.5,
                            circle.y,
                            cell.x + cell.width - (circle.x + day * 0.5),
                            day,
                        )
                    } else {
                        let left = cell.x;
                        LayoutRect::new(left, circle.y, circle.x + day * 0.5 - left, day)
                    };
                    out.push(shape(
                        half,
                        inner,
                        [0.0; 4],
                        s.secondary_container,
                        none,
                        0.0,
                    ));
                }
            } else if self.in_range(date) {
                let band = LayoutRect::new(cell.x, circle.y, cell.width, day);
                out.push(shape(
                    band,
                    inner,
                    [0.0; 4],
                    s.secondary_container,
                    none,
                    0.0,
                ));
            }
            let fill = if selected {
                if off {
                    iron_controls::widget_kit::expressive_support::disabled_container_with(
                        s.on_surface,
                        &theme.state_layers(),
                    )
                } else {
                    s.primary
                }
            } else {
                none
            };
            let border = if !selected && self.today.map(key_of) == Some(key_of(date)) {
                s.outline
            } else {
                none
            };
            out.push(shape(circle, inner, [day * 0.5; 4], fill, border, 1.0));
            let o = InteractionFlags {
                hovered: self.hovered == Some(Hit::Day(i)),
                pressed: self.pressed == Some(Hit::Day(i)),
                focused: self.focused && key_of(self.focus_date) == key_of(date),
            }
            .opacity_with(off, &theme.state_layers());
            if o > 0.0 {
                let mut p = shape(circle, inner, [day * 0.5; 4], none, none, 0.0);
                p.state_color = state_layer(if selected { s.on_primary } else { s.on_surface }, o);
                out.push(p);
            }
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let inner = clip.intersect(rect);
        let pad = self.sizes().padding;
        let ink = |c: Argb| {
            if self.disabled {
                disabled_content_with(s.on_surface, &theme.state_layers())
            } else {
                c
            }
        };
        // Header: small title and large range.
        // MD3 date picker: supporting text LabelLarge; headline HeadlineSmall (the
        // range with full dates does not fit HeadlineLarge in the 360 dp of the
        // container); month/year selector LabelLarge; days and weekdays BodyLarge.
        let title_style = self.metrics.type_style(TypeRole::LabelLarge);
        let range_style = self.metrics.type_style(TypeRole::HeadlineSmall);
        let nav_style = self.metrics.type_style(TypeRole::LabelLarge);
        let weekday_style = self.metrics.type_style(TypeRole::BodyLarge);
        let head = LayoutRect::new(rect.x, rect.y, rect.width, self.header_height());
        let top = LayoutRect::new(
            head.x,
            head.y + self.metrics.padding(8.0),
            head.width,
            self.metrics.text_height(16.0),
        );
        let x = rect.x + pad + self.metrics.padding(12.0);
        out.push(styled_label_command(
            self.title_text(UiStrings::of_theme(theme)),
            x,
            top,
            &title_style,
            ink(s.on_surface_variant),
            inner,
        ));
        let text = iron_engine_core::text::layout::ellipsize_weighted(
            &self.range_text(),
            range_style.size,
            range_style.weight,
            (rect.width - 2.0 * (pad + self.metrics.padding(12.0))).max(1.0),
        );
        let line = LayoutRect::new(
            head.x,
            top.y + top.height,
            head.width,
            head.y + head.height - (top.y + top.height),
        );
        let has = self.start.is_some();
        out.push(styled_label_command(
            &text,
            x,
            line,
            &range_style,
            ink(if has {
                s.on_surface
            } else {
                s.on_surface_variant
            }),
            inner,
        ));
        // Month navigation.
        let nav_row = LayoutRect::new(
            rect.x,
            rect.y + self.header_height(),
            rect.width,
            self.sizes().nav_height,
        );
        let title = self.month_title();
        out.push(styled_label_command(
            &title,
            x,
            nav_row,
            &nav_style,
            ink(s.on_surface_variant),
            inner,
        ));
        for (r, icon) in [
            (self.previous_rect(rect), Md3IconPaths::ARROW_BACK),
            (self.next_rect(rect), Md3IconPaths::ARROW_FORWARD),
        ] {
            let b = centered(r, 24.0, 24.0);
            out.push(TextDrawCommand::icon(
                icon,
                b.x,
                b.y,
                24,
                ink(s.on_surface_variant).to_linear_f32_rgba(),
                inner.to_array(),
            ));
        }
        // Week initials.
        let weekday_row_y = nav_row.y + nav_row.height;
        let cw = self.cell_width(rect);
        for c in 0..7 {
            let Some(initial) = self
                .locale
                .weekday_initials
                .get((c + usize::from(self.locale.first_weekday)) % 7)
            else {
                continue;
            };
            let w = styled_text_width(initial, &weekday_style);
            let row = LayoutRect::new(
                rect.x + pad + self.visual_column(c) as f32 * cw,
                weekday_row_y,
                cw,
                self.sizes().weekday_height,
            );
            out.push(styled_label_command(
                initial,
                row.x + (cw - w) * 0.5,
                row,
                &weekday_style,
                ink(s.on_surface),
                inner,
            ));
        }
        // Dias.
        let day_style = self.metrics.type_style(TypeRole::BodyLarge);
        for (i, date) in self.month_cells() {
            let Some(cell) = self.day_bounds(rect, i) else {
                continue;
            };
            let label = date.day.to_string();
            let w = styled_text_width(&label, &day_style);
            let color = if self.is_endpoint(date) {
                s.on_primary
            } else if self.in_range(date) {
                s.on_secondary_container
            } else {
                s.on_surface
            };
            out.push(styled_label_command(
                &label,
                cell.x + (cell.width - w) * 0.5,
                cell,
                &day_style,
                ink(color),
                inner,
            ));
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Hover, press, focus, range and month are all painted.
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                self.hovered = None;
                self.pressed = None;
                return EventResponse::Handled;
            }
            _ if self.disabled => return EventResponse::Ignored,
            DomEventKind::Focus => {
                self.focused = true;
                return EventResponse::Handled;
            }
            _ => {}
        }
        let hit = self.hit(rect, event.client_x, event.client_y);
        match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = std::mem::replace(&mut self.hovered, hit);
                if previous != hit {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if self.hovered.take().is_some() {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } if hit.is_some() => {
                self.pressed = hit;
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } if self.pressed.is_some() => {
                self.pressed = None;
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel => {
                self.pressed = None;
                self.hovered = None;
                EventResponse::Handled
            }
            DomEventKind::Click => match hit {
                Some(Hit::Previous) => self.shift_month(-1, true),
                Some(Hit::Next) => self.shift_month(1, true),
                Some(Hit::Day(i)) => {
                    let date = self.month_cells().find(|(c, _)| *c == i).map(|(_, d)| d);
                    match date {
                        Some(d) => self.pick(d),
                        None => EventResponse::Ignored,
                    }
                }
                None => EventResponse::Ignored,
            },
            DomEventKind::AccessibilityItem { target, activate } => {
                if target == self.previous_id {
                    return if activate {
                        self.shift_month(-1, true)
                    } else {
                        EventResponse::Handled
                    };
                }
                if target == self.next_id {
                    return if activate {
                        self.shift_month(1, true)
                    } else {
                        EventResponse::Handled
                    };
                }
                let Some(i) = self.cell_ids.iter().position(|id| *id == target) else {
                    return EventResponse::Ignored;
                };
                let Some((_, date)) = self.month_cells().find(|(c, _)| *c == i) else {
                    return EventResponse::Ignored;
                };
                if activate {
                    self.pick(date)
                } else {
                    self.focus_date = date;
                    EventResponse::Handled
                }
            }
            _ if is_activation_key(event) => self.pick(self.focus_date),
            _ => match key_code(event) {
                // The day drawn on that side (the next day is on the
                // left in RTL).
                Some(KEY_LEFT) => self.move_focus_date(if self.rtl { 1 } else { -1 }),
                Some(KEY_RIGHT) => self.move_focus_date(if self.rtl { -1 } else { 1 }),
                Some(KEY_UP) => self.move_focus_date(-7),
                Some(KEY_DOWN) => self.move_focus_date(7),
                Some(KEY_PAGE_UP) => self.shift_month(-1, true),
                Some(KEY_PAGE_DOWN) => self.shift_month(1, true),
                Some(KEY_HOME) => {
                    let dow = (i64::from(self.focus_date.day_of_week()) + 7
                        - i64::from(self.locale.first_weekday))
                        % 7;
                    self.move_focus_date(-dow)
                }
                Some(KEY_END) => {
                    let dow = (i64::from(self.focus_date.day_of_week()) + 7
                        - i64::from(self.locale.first_weekday))
                        % 7;
                    self.move_focus_date(6 - dow)
                }
                _ => EventResponse::Ignored,
            },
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
        // The focus state is painted on the circular day cell of the focused date.
        let day = self.sizes().day_size;
        let focus = key_of(self.focus_date);
        let cell = self
            .month_cells()
            .find(|(_, d)| key_of(*d) == focus)
            .and_then(|(i, _)| self.day_bounds(rect, i));
        match cell {
            Some(cell) => iron_engine_core::core::widget::FocusRing::role(
                theme,
                centered(cell, day, day),
                md3_design::tokens::CornerRole::Full,
                md3_design::shape::CornerSides::All,
            ),
            None => iron_engine_core::core::widget::FocusRing::Own,
        }
    }

    fn tick(&mut self, _dt: f32) -> bool {
        false
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
            .with_label(self.title_text(self.strings).to_owned())
            .with_value(self.range_text())
            .with_focusable(!self.disabled)
            .with_focused(self.focused && !self.disabled)
            .with_disabled(self.disabled);
        node.active_descendant = self
            .cell_index(self.focus_date)
            .and_then(|i| self.cell_ids.get(i).copied());
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let mut nodes: Vec<AccessibleNode> = self
            .month_cells()
            .filter_map(|(i, date)| {
                let cell_id = self.cell_ids.get(i).copied()?;
                let bounds = self.day_bounds(rect, i)?.intersect(rect);
                let mut node = AccessibleNode::new(cell_id, AccessibilityRole::GridCell, bounds)
                    .with_label(self.day_label(date))
                    .with_description(
                        (self.today.map(key_of) == Some(key_of(date)))
                            .then(|| self.locale.today_label.clone()),
                    )
                    .with_focusable(!self.disabled)
                    .with_disabled(self.disabled);
                node.selected = Some(self.is_endpoint(date) || self.in_range(date));
                Some(node)
            })
            .collect();
        for (id, r, label) in [
            (
                self.previous_id,
                self.previous_rect(rect),
                self.locale.previous_month_label.clone(),
            ),
            (
                self.next_id,
                self.next_rect(rect),
                self.locale.next_month_label.clone(),
            ),
        ] {
            nodes.push(
                AccessibleNode::new(id, AccessibilityRole::Button, r)
                    .within(rect)
                    .with_label(label)
                    .with_focusable(!self.disabled)
                    .with_disabled(self.disabled),
            );
        }
        nodes
    }
}
