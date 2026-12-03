//! Implementation of `Md3DatePicker`: construction, configuration and state.

use super::*;
use iron_engine_core::core::dirty::Retained;

/// Diameter of the day indicator of the MD3 date picker.
const DAY_INDICATOR_DP: f32 = 40.0;

/// Default range of the year grid.
const DEFAULT_YEAR_RANGE: (i32, i32) = (1900, 2100);

impl Md3DatePicker {
    /// Creates a picker for month `month` of year `year`, with no selected date.
    pub fn new(year: i32, month: u8) -> Self {
        Self {
            max_width: iron_engine_core::css::MaxWidth::dp(360.0),
            metrics: UiMetrics::default(),
            cell_ids: std::array::from_fn(|_| WidgetId::next()),
            id: WidgetId::next(),
            is_focused: false,
            year: year.clamp(1, 9998),
            month: month.clamp(1, 12),
            selected_date: None,
            on_date_selected: None,
            today: None,
            locale: CalendarLocale::default(),
            focused_date: None,
            disabled: false,
            disabled_bind: None,
            view: DatePickerView::Days,
            year_range: DEFAULT_YEAR_RANGE,
            year_ids: (DEFAULT_YEAR_RANGE.0..=DEFAULT_YEAR_RANGE.1)
                .map(|_| WidgetId::next())
                .collect(),
            month_ids: std::array::from_fn(|_| WidgetId::next()),
            title_id: WidgetId::next(),
            pending_year: year.clamp(1, 9998),
            focused_year: year.clamp(1, 9998),
            focused_month: month.clamp(1, 12),
            year_first_row: 0,
            year_visible_rows: 5,
            retained: Retained::new(),
            keyed: std::cell::Cell::new(0),
            painted: Default::default(),
            rtl: false,
        }
    }

    /// Year range of the year grid (inclusive, 1..=9998; default 1900..=2100).
    /// Reversed values are swapped.
    pub fn with_year_range(mut self, min: i32, max: i32) -> Self {
        let (a, b) = (min.clamp(1, 9998), max.clamp(1, 9998));
        self.year_range = (a.min(b), a.max(b));
        self.year_ids = (self.year_range.0..=self.year_range.1)
            .map(|_| WidgetId::next())
            .collect();
        self.focused_year = self
            .focused_year
            .clamp(self.year_range.0, self.year_range.1);
        self
    }

    /// Year range of the year grid (inclusive).
    pub fn year_range(&self) -> (i32, i32) {
        self.year_range
    }

    /// Visible grid.
    pub fn view(&self) -> DatePickerView {
        self.view
    }

    /// Changes the visible grid. `Days` discards a chosen year that has no month yet.
    pub fn set_view(&mut self, view: DatePickerView) {
        match view {
            DatePickerView::Days => {}
            DatePickerView::Years => {
                self.pending_year = self.year;
                self.focused_year = self.year.clamp(self.year_range.0, self.year_range.1);
                let rows = self.year_visible_rows.max(1);
                self.year_first_row = self.year_row(self.focused_year).saturating_sub(rows / 2);
                self.clamp_year_scroll();
            }
            DatePickerView::Months => {
                if self.view != DatePickerView::Years {
                    self.pending_year = self.year;
                }
                self.focused_month = self.month;
            }
        }
        self.view = view;
    }

    /// How many years the range has.
    pub(super) fn year_count(&self) -> usize {
        (self.year_range.1 - self.year_range.0 + 1).max(1) as usize
    }
    pub(super) fn year_row(&self, year: i32) -> usize {
        (year.clamp(self.year_range.0, self.year_range.1) - self.year_range.0) as usize / 3
    }
    pub(super) fn clamp_year_scroll(&mut self) {
        let total = self.year_count().div_ceil(3);
        let max_first = total.saturating_sub(self.year_visible_rows.max(1));
        self.year_first_row = self.year_first_row.min(max_first);
    }
    /// Scrolls the year grid until the focused year is shown.
    pub(super) fn ensure_year_visible(&mut self) {
        let row = self.year_row(self.focused_year);
        let rows = self.year_visible_rows.max(1);
        if row < self.year_first_row {
            self.year_first_row = row;
        } else if row >= self.year_first_row + rows {
            self.year_first_row = row + 1 - rows;
        }
        self.clamp_year_scroll();
    }
    /// Chooses the year on the year grid and opens the month grid.
    pub(super) fn choose_year(&mut self, year: i32) {
        self.pending_year = year.clamp(self.year_range.0, self.year_range.1);
        self.focused_year = self.pending_year;
        self.focused_month = self.month;
        self.view = DatePickerView::Months;
    }
    /// Chooses the month: shows its days, without selecting a date.
    pub(super) fn choose_month(&mut self, month: u8) {
        let day = self.focused_date().day;
        let (year, month) = (self.pending_year.clamp(1, 9998), month.clamp(1, 12));
        self.year = year;
        self.month = month;
        self.focused_date = Some(CalendarDate::new(
            year,
            month,
            day.min(CalendarDate::days_in_month(year, month)),
        ));
        self.view = DatePickerView::Days;
    }
    /// Area below the title, used by the year and month grids.
    pub(super) fn body_rect(&self, rect: LayoutRect) -> LayoutRect {
        self.body_rect_at(rect, self.header_height(rect.width))
    }
    /// [`body_rect`](Self::body_rect) under a header of `header`
    /// dp, measured once by the caller (the header wraps the title).
    pub(super) fn body_rect_at(&self, rect: LayoutRect, header: f32) -> LayoutRect {
        let top = rect.y + header;
        LayoutRect::new(
            rect.x,
            top,
            rect.width,
            (rect.y + rect.height - top - 8.0).max(0.0),
        )
    }
    pub(super) fn year_row_height(&self) -> f32 {
        self.cell_height() + 12.0
    }
    pub(super) fn visible_year_rows(&self, rect: LayoutRect) -> usize {
        ((self.body_rect(rect).height / self.year_row_height()).floor() as usize).max(1)
    }
    /// Rectangle of the year at index `index` (0 = start of the range), already scrolled.
    pub fn year_bounds(&self, rect: LayoutRect, index: usize) -> Option<LayoutRect> {
        self.year_bounds_in(rect, self.body_rect(rect), index)
    }
    /// [`year_bounds`](Self::year_bounds) in a body measured once.
    pub(super) fn year_bounds_in(
        &self,
        rect: LayoutRect,
        body: LayoutRect,
        index: usize,
    ) -> Option<LayoutRect> {
        (index < self.year_count()).then(|| {
            let w = ((rect.width - 24.0) / 3.0).max(0.0);
            let row = (index / 3) as f32 - self.year_first_row as f32;
            LayoutRect::new(
                rect.x + 12.0 + (index % 3) as f32 * w,
                body.y + row * self.year_row_height(),
                w,
                self.year_row_height(),
            )
        })
    }
    /// Rectangle of the month at index `index` (0 = January) on the 3 × 4 grid.
    pub fn month_bounds(&self, rect: LayoutRect, index: usize) -> Option<LayoutRect> {
        self.month_bounds_in(rect, self.body_rect(rect), index)
    }
    /// [`month_bounds`](Self::month_bounds) in a body measured once.
    pub(super) fn month_bounds_in(
        &self,
        rect: LayoutRect,
        body: LayoutRect,
        index: usize,
    ) -> Option<LayoutRect> {
        (index < 12).then(|| {
            let w = ((rect.width - 24.0) / 3.0).max(0.0);
            let h = (body.height / 4.0).clamp(0.0, 64.0);
            LayoutRect::new(
                rect.x + 12.0 + (index % 3) as f32 * w,
                body.y + (index / 3) as f32 * h,
                w,
                h,
            )
        })
    }
    /// Tappable area of the title (opens/closes the year grid).
    pub(super) fn title_bounds(&self, rect: LayoutRect) -> LayoutRect {
        // In the day grid the title ends where the two 48 dp month
        // arrows start.
        let right = if self.view == DatePickerView::Days {
            (2.0 * self.metrics.components().touch_target).max(92.0)
        } else {
            12.0
        };
        LayoutRect::new(
            rect.x + 12.0,
            rect.y,
            (rect.width - 12.0 - right).max(0.0),
            self.header_height(rect.width),
        )
    }

    with_id_builder!();

    with_max_width_builder!(
        /// The widest the picker gets, in dp. The default is 360 (seven
        /// 48 dp columns and the margins); `None` lets it take all the room
        /// its container gives.
        field max_width
    );

    with_disabled_prop_builder!(
        /// Disabled: the grid does not respond to pointer or keyboard. Accepts a
        /// fixed value or a reactive signal.
        plain
    );

    /// Inverse of [`with_disabled`](Self::with_disabled); accepts the same sources.
    pub fn with_enabled(self, enabled: impl Into<Prop<bool>>) -> Self {
        self.with_disabled(enabled.into().negate())
    }

    /// Disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Date with keyboard focus in the visible month: the last focused one, else
    /// the selected one, else today, else day 1 (each only if it belongs to the month).
    pub fn focused_date(&self) -> CalendarDate {
        let in_view = |d: &CalendarDate| d.year == self.year && d.month == self.month;
        self.focused_date
            .filter(in_view)
            .or(self.selected_date.filter(in_view))
            .or(self.today.filter(in_view))
            .unwrap_or(CalendarDate::new(self.year, self.month, 1))
    }

    /// Moves focus to `date` and shows its month.
    pub fn set_focused_date(&mut self, date: CalendarDate) {
        let mut d = date;
        d.year = d.year.clamp(1, 9998);
        d.month = d.month.clamp(1, 12);
        d.day = d.day.clamp(1, CalendarDate::days_in_month(d.year, d.month));
        self.year = d.year;
        self.month = d.month;
        self.focused_date = Some(d);
    }

    /// Selects `date` (focus too) and calls `on_date_selected`.
    pub(super) fn select(&mut self, date: CalendarDate) {
        self.focused_date = Some(date);
        self.selected_date = Some(date);
        if let Some(cb) = &self.on_date_selected {
            cb(date);
        }
    }

    /// Changes the selected date (`None` clears the selection).
    pub fn set_selected_date(&mut self, date: Option<CalendarDate>) {
        self.selected_date = date;
    }

    /// Changes today's date marked on the grid (`None` removes the mark).
    pub fn set_today(&mut self, today: Option<CalendarDate>) {
        self.today = today;
    }

    /// Changes the locale for dates and names.
    pub fn set_locale(&mut self, locale: CalendarLocale) {
        self.locale = locale;
    }

    /// Sets the callback invoked when a date is selected.
    pub fn with_on_date_selected(mut self, cb: impl Fn(CalendarDate) + 'static) -> Self {
        self.on_date_selected = Some(Arc::new(cb));
        self
    }

    /// Alias of [`with_on_date_selected`](Self::with_on_date_selected) (naming convention).
    pub fn with_on_change(self, cb: impl Fn(CalendarDate) + 'static) -> Self {
        self.with_on_date_selected(cb)
    }

    /// Sets the language and calendar rules used on the grid.
    pub fn with_locale(mut self, locale: CalendarLocale) -> Self {
        self.locale = locale;
        self
    }

    /// Sets today's date, marked with an outline.
    pub fn with_today(mut self, today: CalendarDate) -> Self {
        self.today = Some(today);
        self
    }

    /// Sets the initially selected date.
    pub fn with_selected_date(mut self, date: CalendarDate) -> Self {
        self.selected_date = Some(date);
        self
    }

    /// "Month Year" title (abbreviated on narrow widths).
    /// Follows `locale.month_year_pattern` via [`DateFormat`]; the short
    /// form swaps the month name (`MMMM`) for the abbreviation (`MMM`).
    pub fn title(&self, short: bool) -> String {
        // In the month grid the title already shows the chosen year.
        let year = if self.view == DatePickerView::Months {
            self.pending_year
        } else {
            self.year
        };
        let date = CalendarDate::new(year, self.month, 1);
        if short {
            let pattern = self.locale.month_year_pattern.replace("MMMM", "MMM");
            DateFormat::pattern(&self.locale, &pattern).format(date)
        } else {
            DateFormat::month_year(&self.locale).format(date)
        }
    }
    pub(super) fn header(&self, width: f32) -> Vec<String> {
        header_lines(
            &header_style(&self.metrics),
            &self.title(width < 300.0),
            width,
        )
    }
    pub(super) fn header_height(&self, width: f32) -> f32 {
        date_header_height(&self.metrics, self.header(width).len())
    }
    /// A day row is at least a touch target tall (48 dp), as the MD3
    /// date picker lays its grid; the 40 dp indicator sits in the middle.
    pub(super) fn cell_height(&self) -> f32 {
        self.metrics
            .row_height(self.metrics.components().control.chip_height, 20.0, 6.0)
            .max(self.metrics.components().touch_target)
    }
    /// The round 40 dp day indicator (selection, today, focus) in the
    /// middle of a day cell, smaller when the cell is.
    pub(super) fn day_indicator(cell: LayoutRect) -> LayoutRect {
        let side = (cell.width - 4.0)
            .min(cell.height - 4.0)
            .clamp(0.0, DAY_INDICATOR_DP);
        LayoutRect::new(
            cell.x + (cell.width - side) * 0.5,
            cell.y + (cell.height - side) * 0.5,
            side,
            side,
        )
    }
    pub(super) fn grid_y(&self, width: f32) -> f32 {
        self.header_height(width) + self.metrics.text_height(30.0)
    }
    /// Shared logical day geometry for painting, pointer input and accessibility.
    pub fn day_bounds(&self, rect: LayoutRect, index: usize) -> Option<LayoutRect> {
        self.day_bounds_at(rect, self.grid_y(rect.width), index)
    }
    /// [`day_bounds`](Self::day_bounds) under a grid that starts
    /// `grid_y` dp below the top, measured once by the caller (not once per cell).
    pub(super) fn day_bounds_at(
        &self,
        rect: LayoutRect,
        grid_y: f32,
        index: usize,
    ) -> Option<LayoutRect> {
        (index < 42).then(|| {
            let w = ((rect.width - 24.0) / 7.0).max(0.0);
            LayoutRect::new(
                rect.x + 12.0 + self.visual_column(index % 7) as f32 * w,
                rect.y + grid_y + (index / 7) as f32 * self.cell_height(),
                w,
                self.cell_height(),
            )
        })
    }
    /// Where grid column `column` (0 to 6, in the locale's week order)
    /// is drawn, counted from the left: reversed in RTL. Its own inverse, so
    /// it also maps a drawn column back to the grid column.
    pub(super) fn visual_column(&self, column: usize) -> usize {
        if self.rtl {
            6_usize.saturating_sub(column)
        } else {
            column
        }
    }
    /// 42-cell grid starting at `locale.first_weekday`.
    pub fn get_month_grid(&self) -> MonthGrid {
        month_grid(self.year, self.month, self.locale.first_weekday)
    }

    /// Advances to the next month (changes the year in December).
    pub fn next_month(&mut self) {
        if self.month == 12 {
            self.year = self.year.saturating_add(1).clamp(1, 9998);
            self.month = 1;
        } else {
            self.month += 1;
        }
    }

    /// Goes back to the previous month (changes the year in January).
    pub fn prev_month(&mut self) {
        if self.month == 1 {
            self.year = self.year.saturating_sub(1).clamp(1, 9998);
            self.month = 12;
        } else {
            self.month -= 1;
        }
    }
}
