//! Implementation of `Md3DatePicker`: construction, configuration and state.

use super::*;
use crate::pickers_family::limits::{
    calendar_view_builders, date_limits_builders, CalendarView, CalendarViewChange, DateLimits,
};
use iron_engine_core::core::dirty::{Dirty, Retained};
use md3_design::motion::CalendarKind;

/// Diameter of the day indicator of the MD3 date picker.
const DAY_INDICATOR_DP: f32 = 40.0;

impl Md3DatePicker {
    /// Creates a picker for month `month` of year `year` (Gregorian), with
    /// no selected date.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(year: i32, month: u8) -> Self {
        let rules = DateRules::default();
        let first = rules.clamp(CalendarDate::new(year, month.clamp(1, 12), 1));
        Self {
            max_width: iron_engine_core::css::MaxWidth::dp(360.0),
            metrics: UiMetrics::default(),
            cell_ids: std::array::from_fn(|_| WidgetId::next()),
            id: WidgetId::next(),
            is_focused: false,
            year: first.year,
            month: first.month,
            selected_date: None,
            on_date_selected: None,
            today: None,
            locale: CalendarLocale::default(),
            focused_date: None,
            disabled: false,
            disabled_bind: None,
            view: DatePickerView::Days,
            rules,
            explicit_calendar: None,
            explicit_first_weekday: None,
            mode: DatePickerMode::Calendar,
            mode_toggle: false,
            typed: String::new(),
            typed_error: None,
            title_id: WidgetId::next(),
            pending_year: first.year,
            focused_year: first.year,
            focused_month: first.month,
            year_first_row: 0,
            year_visible_rows: 5,
            retained: Retained::new(),
            keyed: std::cell::Cell::new(0),
            painted: Default::default(),
            rtl: false,
            style: iron_controls::widget_kit::style::StyleOverride::NONE,
            cells_fade: Default::default(),
            hover_cell: None,
        }
    }

    iron_controls::style_override_builders!();
    date_limits_builders!();

    fn update_date_limits(&mut self, change: impl FnOnce(&mut DateLimits)) {
        change(&mut self.rules.limits);
        self.rules_changed();
    }

    fn read_date_limits(&self) -> DateLimits {
        self.rules.limits.clone()
    }

    /// The limits, the year range or the calendar changed: the displayed
    /// month and the keyboard date are brought inside, and all is drawn again.
    fn rules_changed(&mut self) {
        if !self.rules.month_visible(self.year, self.month) {
            let start = self.rules.calendar.month_start(self.year, self.month);
            (self.year, self.month) = self.rules.month_of(self.rules.clamp(start));
        }
        self.pending_year = self.year;
        let (first, last) = self.rules.years();
        self.focused_year = self.focused_year.clamp(first, last);
        self.focused_month = self
            .focused_month
            .clamp(1, self.rules.months_in_year(self.year));
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    calendar_view_builders!();

    /// Applies one calendar setting. The year range brings the displayed
    /// month inside; the year grid then offers the years of the calendar
    /// system inside it, and the month arrows and the keyboard stop at it.
    /// A calendar system or a first day of the week chosen here is kept
    /// over the locale's.
    fn change_calendar_view(&mut self, change: CalendarViewChange) {
        match change {
            CalendarViewChange::YearRange(range) => {
                self.rules.year_range = range;
                self.rules_changed();
            }
            CalendarViewChange::Calendar(calendar) => {
                self.explicit_calendar = Some(calendar);
                self.apply_calendar(calendar);
            }
            CalendarViewChange::FirstWeekday(first) => {
                self.explicit_first_weekday = Some(first);
                self.locale.first_weekday = first;
                self.retained
                    .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
            }
        }
    }

    fn read_calendar_view(&self) -> CalendarView {
        CalendarView {
            calendar: self.rules.calendar,
            year_range: self.rules.year_range,
            first_weekday: self.locale.first_weekday,
        }
    }

    /// Switches the system, showing the month of the keyboard date.
    fn apply_calendar(&mut self, calendar: CalendarKind) {
        self.locale.set_calendar(calendar);
        if calendar == self.rules.calendar {
            return;
        }
        let shown = self.focused_date();
        self.rules.calendar = calendar;
        (self.year, self.month) = self.rules.month_of(shown);
        self.rules_changed();
    }

    /// The pencil button in the header that switches between picking on
    /// the calendar and typing the date ([`DatePickerMode`]), as in the MD3
    /// modal date picker. Off by default.
    ///
    /// Leaving the typing mode with the button takes the typed text as
    /// Enter does: a date the format reads and the limits allow is selected
    /// and reported. A text that is not such a date is dropped: the
    /// selected date stays and no error is shown.
    #[must_use]
    pub fn with_mode_toggle(mut self, toggle: bool) -> Self {
        self.mode_toggle = toggle;
        self
    }

    /// Starts picking on the calendar or typing the date (see
    /// [`set_mode`](Self::set_mode)), as `Md3TimePicker::with_mode` starts
    /// on the hours or the minutes.
    #[must_use]
    pub fn with_mode(mut self, mode: DatePickerMode) -> Self {
        self.set_mode(mode);
        self
    }

    /// Picking or typing.
    pub fn mode(&self) -> DatePickerMode {
        self.mode
    }

    /// Changes between picking and typing. Typing starts from the selected
    /// date in the locale's short format. A change made by the app drops
    /// the typed text and reports nothing; the pencil button takes it first
    /// (see [`with_mode_toggle`](Self::with_mode_toggle)).
    pub fn set_mode(&mut self, mode: DatePickerMode) {
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        self.view = DatePickerView::Days;
        self.typed = self
            .selected_date
            .map_or_else(String::new, |d| DateFormat::short(&self.locale).format(d));
        self.typed_error = None;
        self.hover_cell = None;
        self.retained.mark(Dirty::ALL);
    }

    /// The text typed in the input mode.
    pub fn typed_text(&self) -> &str {
        &self.typed
    }

    /// Why the typed text was not taken.
    pub fn typed_error(&self) -> Option<TypedDateError> {
        self.typed_error
    }

    /// Reads the typed text: a date the format reads and the limits allow
    /// is selected, and reported only when it is not the date already
    /// selected (Enter then blur, or a blur with nothing typed, report
    /// nothing); anything else is kept with its error.
    pub(super) fn commit_typed(&mut self) {
        let text = self.typed.trim();
        if text.is_empty() {
            self.typed_error = None;
            return;
        }
        match DateFormat::short(&self.locale).parse(text) {
            None => self.typed_error = Some(TypedDateError::Format),
            Some(date) => match self.rules.reason(date) {
                Some(reason) => self.typed_error = Some(TypedDateError::Limits(reason)),
                None => {
                    self.typed_error = None;
                    self.set_focused_date(date);
                    if self.selected_date != Some(date) {
                        self.select(date);
                    }
                }
            },
        }
    }

    /// Index, in the 42-cell grid, of the day cell at a point.
    pub(super) fn day_index_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        let grid_y = self.grid_y(rect.width);
        (0..42).find(|index| {
            self.day_bounds_at(rect, grid_y, *index)
                .is_some_and(|cell| cell.contains_point(x, y))
        })
    }

    /// `date` may be chosen (inside the bounds, not unavailable).
    pub fn is_date_allowed(&self, date: CalendarDate) -> bool {
        self.rules.allows(date)
    }

    /// The interaction state of the day cell `index` showing `cell`:
    /// selected (the chosen date), hovered, focused (the keyboard date,
    /// while the focus shows) and disabled (the picker, or a day that
    /// cannot be chosen).
    pub(super) fn day_state(
        &self,
        index: usize,
        cell: CalendarDate,
    ) -> md3_design::app_style::InteractionState {
        let live = !self.disabled;
        md3_design::app_style::InteractionState::REST
            .selected(self.selected_date == Some(cell))
            .hovered(live && self.hover_cell == Some(index))
            .focused(
                live && self.is_focused
                    && cell == self.focused_date()
                    && iron_engine_core::core::interaction::focus_visible(),
            )
            .disabled(self.disabled || !self.rules.allows(cell))
    }

    /// The day cell whose style fades: the one under the pointer, else the
    /// one with the keyboard focus.
    pub(super) fn hot_day(&self) -> Option<(usize, md3_design::app_style::InteractionState)> {
        if self.disabled
            || self.view != DatePickerView::Days
            || self.mode != DatePickerMode::Calendar
        {
            return None;
        }
        let grid = self.get_month_grid();
        let index = self.hover_cell.or_else(|| {
            let focused = self.focused_date();
            (self.is_focused && iron_engine_core::core::interaction::focus_visible())
                .then(|| grid.cells.iter().position(|c| *c == focused))
                .flatten()
        })?;
        let cell = *grid.cells.get(index)?;
        Some((index, self.day_state(index, cell)))
    }

    /// What the theme or the instance sets for the interaction state of the
    /// day cell `index` showing `cell`; empty when nothing is set.
    pub(super) fn day_mix(
        &self,
        theme: &ThemeManager,
        index: usize,
        cell: CalendarDate,
        height: f32,
    ) -> iron_controls::widget_kit::state_fade::StateMix {
        self.cells_fade.mix(
            theme,
            md3_design::app_style::StyleSlot::DateCell,
            &self.style,
            height,
            index,
            || self.day_state(index, cell),
        )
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
                let (first, last) = self.grid_years();
                self.pending_year = self.year;
                self.focused_year = self.year.clamp(first, last);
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
        // The pointer is over another grid now.
        self.hover_cell = None;
    }

    /// The first and last years of the year grid, in the calendar system.
    pub(super) fn grid_years(&self) -> (i32, i32) {
        self.rules.years()
    }

    /// Id of the year at index `index` of the year grid.
    pub(super) fn year_id(&self, index: usize) -> WidgetId {
        WidgetId::from_key((self.id.0, "year", index))
    }

    /// Id of the month at index `index` (0 = first month) of the month grid.
    pub(super) fn month_id(&self, index: usize) -> WidgetId {
        WidgetId::from_key((self.id.0, "month", index))
    }

    /// How many months the month grid shows (the months of the chosen year).
    pub(super) fn month_count(&self) -> usize {
        usize::from(self.rules.months_in_year(self.pending_year))
    }

    /// The month may be chosen on the month grid (some day of it is inside
    /// the bounds).
    pub(super) fn month_enabled(&self, month: u8) -> bool {
        self.rules.month_visible(self.pending_year, month)
    }

    /// How many years the range has.
    pub(super) fn year_count(&self) -> usize {
        let (first, last) = self.grid_years();
        (last - first + 1).max(1) as usize
    }
    pub(super) fn year_row(&self, year: i32) -> usize {
        let (first, last) = self.grid_years();
        (year.clamp(first, last) - first) as usize / 3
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
    /// Chooses the year on the year grid and opens the month grid, with
    /// the focus on the displayed month in that year (the same month by
    /// name: Nisan stays Nisan across a Hebrew leap year), else the next
    /// month that may be chosen.
    pub(super) fn choose_year(&mut self, year: i32) {
        let (first, last) = self.grid_years();
        self.pending_year = year.clamp(first, last);
        self.focused_year = self.pending_year;
        let months = self.rules.months_in_year(self.pending_year);
        let same = self
            .rules
            .calendar
            .same_month_in(self.year, self.month, self.pending_year);
        self.focused_month = (same..=months)
            .chain(1..=months)
            .find(|m| self.month_enabled(*m))
            .unwrap_or(1);
        self.view = DatePickerView::Months;
        self.hover_cell = None;
    }
    /// Chooses the month: shows its days, without selecting a date. A month
    /// with no day inside the bounds is not chosen.
    pub(super) fn choose_month(&mut self, month: u8) {
        if !self.month_enabled(month) {
            return;
        }
        let day = self.rules.day_of(self.focused_date());
        let (year, month) = (self.pending_year, month);
        self.year = year;
        self.month = month;
        self.focused_date = self.rules.day_in_month(year, month, day).or_else(|| {
            Some(
                self.rules
                    .clamp(self.rules.calendar.month_start(year, month)),
            )
        });
        self.view = DatePickerView::Days;
        self.hover_cell = None;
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
    /// Rectangle of the month at index `index` (0 = first month) on the
    /// month grid: three columns, as many rows as the year has months for.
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
        let count = self.month_count();
        (index < count).then(|| {
            let rows = count.div_ceil(3).max(1) as f32;
            let w = ((rect.width - 24.0) / 3.0).max(0.0);
            let h = (body.height / rows).clamp(0.0, 64.0);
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
        // arrows start, and before the mode button.
        let touch = self.metrics.components().touch_target;
        let right = if self.view == DatePickerView::Days && self.mode == DatePickerMode::Calendar {
            (2.0 * touch).max(92.0)
        } else {
            12.0
        } + if self.mode_toggle { touch } else { 0.0 };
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
    /// the selected one, else today, else the first allowed day of the month
    /// (each only if it belongs to the month).
    pub fn focused_date(&self) -> CalendarDate {
        let shown = (self.year, self.month);
        let in_view = |d: &CalendarDate| self.rules.month_of(*d) == shown;
        self.focused_date
            .filter(in_view)
            .or(self.selected_date.filter(in_view))
            .or(self.today.filter(|d| in_view(d) && self.rules.allows(*d)))
            .or_else(|| self.rules.day_in_month(self.year, self.month, 1))
            .unwrap_or_else(|| self.rules.calendar.month_start(self.year, self.month))
    }

    /// Moves focus to `date` (kept inside the bounds) and shows its month.
    pub fn set_focused_date(&mut self, date: CalendarDate) {
        let d = self.rules.clamp(date);
        (self.year, self.month) = self.rules.month_of(d);
        self.focused_date = Some(d);
    }

    /// Selects `date` (focus too) and calls `on_date_selected`; a date that
    /// cannot be chosen is ignored.
    pub(super) fn select(&mut self, date: CalendarDate) {
        if !self.rules.allows(date) {
            return;
        }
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

    /// Changes the locale for dates and names. A calendar chosen with
    /// [`with_calendar`](Self::with_calendar) and a first day of the week
    /// chosen with [`with_first_weekday`](Self::with_first_weekday) are kept.
    pub fn set_locale(&mut self, locale: CalendarLocale) {
        let calendar = self.explicit_calendar.unwrap_or(locale.calendar);
        self.locale = locale;
        if let Some(first) = self.explicit_first_weekday {
            self.locale.first_weekday = first;
        }
        self.apply_calendar(calendar);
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
        self.set_locale(locale);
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
        let month = self.month.min(self.rules.months_in_year(year));
        let date = self.rules.calendar.month_start(year, month);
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
    /// Margin on each side of the day grid of a picker `width` dp wide.
    pub(super) fn grid_margin(&self, width: f32) -> f32 {
        let touch = self.metrics.components().touch_target;
        crate::pickers_family::day_grid_margin(width, touch, 12.0)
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
            let margin = self.grid_margin(rect.width);
            let w = ((rect.width - 2.0 * margin) / 7.0).max(0.0);
            LayoutRect::new(
                rect.x + margin + self.visual_column(index % 7) as f32 * w,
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
    /// 42-cell grid starting at `locale.first_weekday`, in the calendar system.
    pub fn get_month_grid(&self) -> MonthGrid {
        self.rules
            .grid(self.year, self.month, self.locale.first_weekday)
    }

    /// The previous or next month may be shown.
    pub fn can_step_month(&self, forward: bool) -> bool {
        self.rules
            .step_month(self.year, self.month, if forward { 1 } else { -1 })
            .is_some()
    }

    /// Advances to the next month of the calendar system; stops at the
    /// latest month that may be shown.
    pub fn next_month(&mut self) {
        if let Some((year, month)) = self.rules.step_month(self.year, self.month, 1) {
            (self.year, self.month) = (year, month);
        }
    }

    /// Goes back to the previous month; stops at the earliest month that
    /// may be shown.
    pub fn prev_month(&mut self) {
        if let Some((year, month)) = self.rules.step_month(self.year, self.month, -1) {
            (self.year, self.month) = (year, month);
        }
    }
}
