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
//! range); the third restarts. Days of the neighbouring months are shown
//! dimmed and can be chosen, as in `Md3DatePicker`.
//!
//! Limits: the earliest and latest dates and unavailable days
//! (`with_min_date`, `with_max_date`, `with_date_unavailable`) are shown
//! disabled and cannot be chosen; a range cannot cross an unavailable day
//! unless [`with_allow_unavailable_in_range`](Md3DateRangePicker::with_allow_unavailable_in_range).
//! The months follow the calendar system ([`with_calendar`](Md3DateRangePicker::with_calendar)).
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

use crate::pickers_family::limits::{
    calendar_view_builders, date_limits_builders, CalendarView, CalendarViewChange, DateLimits,
};
use crate::pickers_family::pickers::{CalendarLocale, DateFormat, DateRules};
use iron_controls::widget_kit::expressive_support::{
    centered, disabled_content_with, is_activation_key, key_code, shape, state_layer,
    styled_label_command, styled_text_width, InteractionFlags, KEY_DOWN, KEY_END, KEY_HOME,
    KEY_LEFT, KEY_PAGE_DOWN, KEY_PAGE_UP, KEY_RIGHT, KEY_UP,
};
use md3_design::motion::CalendarKind;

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
    /// Calendar system, limits and year range.
    rules: DateRules,
    /// Calendar system chosen with `with_calendar`; `None` follows the locale.
    explicit_calendar: Option<CalendarKind>,
    /// First day of the week chosen with `with_first_weekday`.
    explicit_first_weekday: Option<u8>,
    /// A range may span unavailable days.
    allow_unavailable_in_range: bool,
    previous_id: WidgetId,
    next_id: WidgetId,
    on_range_change: Option<RangeCallback>,
    on_month_change: Option<MonthCallback>,
    retained: Retained,
    /// Text direction of the last layout. In RTL the day grid and the
    /// weekday headers run from the right, and Left/Right swap.
    rtl: bool,
    /// Explicit changes over the theme's `DateCell` slot, which the day
    /// cells follow.
    style: iron_controls::widget_kit::style::StyleOverride,
    /// Change between the styles of two interaction states, per day cell
    /// (keyed by the index in the grid).
    cells_fade: iron_controls::widget_kit::state_fade::ItemFade<usize>,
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
    /// Creates the picker with the displayed month and year (Gregorian).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(year: i32, month: u8) -> Self {
        let rules = DateRules::default();
        let first = rules.clamp(CalendarDate::new(year, month.clamp(1, 12), 1));
        let (year, month) = (first.year, first.month);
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
            focus_date: first,
            focused: false,
            disabled: false,
            hovered: None,
            pressed: None,
            cell_ids: (0..42).map(|_| WidgetId::next()).collect(),
            rules,
            explicit_calendar: None,
            explicit_first_weekday: None,
            allow_unavailable_in_range: false,
            previous_id: WidgetId::next(),
            next_id: WidgetId::next(),
            on_range_change: None,
            on_month_change: None,
            retained: Retained::new(),
            rtl: false,
            style: iron_controls::widget_kit::style::StyleOverride::NONE,
            cells_fade: Default::default(),
        }
    }

    with_id_builder!();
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
    /// month and the keyboard date are brought inside.
    fn rules_changed(&mut self) {
        if !self.rules.month_visible(self.year, self.month) {
            let start = self.rules.calendar.month_start(self.year, self.month);
            (self.year, self.month) = self.rules.month_of(self.rules.clamp(start));
        }
        self.focus_date = self.rules.clamp(self.focus_date);
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
    }

    /// A range may span unavailable days (only its ends must be
    /// available). Off by default: a range across an unavailable day is
    /// not taken, and the second click starts a new range.
    #[must_use]
    pub fn with_allow_unavailable_in_range(mut self, allow: bool) -> Self {
        self.set_allow_unavailable_in_range(allow);
        self
    }

    /// See [`with_allow_unavailable_in_range`](Self::with_allow_unavailable_in_range).
    pub fn set_allow_unavailable_in_range(&mut self, allow: bool) {
        self.allow_unavailable_in_range = allow;
    }

    /// A range may span unavailable days.
    pub fn allows_unavailable_in_range(&self) -> bool {
        self.allow_unavailable_in_range
    }

    calendar_view_builders!();

    /// Applies one calendar setting, the same as `Md3DatePicker`'s: the
    /// month arrows and the keyboard stop at the year range, and a calendar
    /// system or a first day of the week chosen here is kept over the
    /// locale's.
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
                self.retained.mark(Dirty::PAINT | Dirty::TEXT);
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

    fn apply_calendar(&mut self, calendar: CalendarKind) {
        self.locale.set_calendar(calendar);
        if calendar == self.rules.calendar {
            return;
        }
        // The month of the keyboard date, in the new system.
        let shown = self.focus_date;
        self.rules.calendar = calendar;
        (self.year, self.month) = self.rules.month_of(shown);
        self.rules_changed();
    }

    /// `date` may be chosen (inside the bounds, not unavailable).
    pub fn is_date_allowed(&self, date: CalendarDate) -> bool {
        self.rules.allows(date)
    }

    /// The interaction state of the day cell `index` showing `date`:
    /// selected (an end of the range), hovered, pressed, focused (the
    /// keyboard date) and disabled.
    fn day_state(
        &self,
        index: usize,
        date: CalendarDate,
    ) -> md3_design::app_style::InteractionState {
        let base = md3_design::app_style::InteractionState::REST.selected(self.is_endpoint(date));
        InteractionFlags {
            hovered: self.hovered == Some(Hit::Day(index)),
            pressed: self.pressed == Some(Hit::Day(index)),
            // Shown only while the focus is visible (keyboard).
            focused: self.focused && key_of(self.focus_date) == key_of(date),
        }
        .interaction(self.disabled || !self.rules.allows(date), base)
    }

    /// The day cell whose style fades: the pressed one, else the one under
    /// the pointer, else the one with the keyboard focus.
    fn hot_day(&self) -> Option<(usize, md3_design::app_style::InteractionState)> {
        if self.disabled {
            return None;
        }
        let pointed = [self.pressed, self.hovered]
            .into_iter()
            .find_map(|hit| match hit {
                Some(Hit::Day(index)) => Some(index),
                _ => None,
            });
        let (index, date) = match pointed {
            Some(index) => self
                .month_cells()
                .find(|(i, _, _)| *i == index)
                .map(|(i, d, _)| (i, d))?,
            None if self.focused && iron_engine_core::core::interaction::focus_visible() => self
                .month_cells()
                .find(|(_, d, _)| key_of(*d) == key_of(self.focus_date))
                .map(|(i, d, _)| (i, d))?,
            None => return None,
        };
        Some((index, self.day_state(index, date)))
    }

    /// What the theme or the instance sets for the interaction state of the
    /// day cell `index` showing `date`; empty when nothing is set.
    fn day_mix(
        &self,
        theme: &ThemeManager,
        index: usize,
        date: CalendarDate,
    ) -> iron_controls::widget_kit::state_fade::StateMix {
        self.cells_fade.mix(
            theme,
            md3_design::app_style::StyleSlot::DateCell,
            &self.style,
            self.sizes().day_size,
            index,
            || self.day_state(index, date),
        )
    }

    with_max_width_builder!(
        /// The widest the picker gets, in dp. The default is the
        /// width of the theme's metrics; `None` lets it take all the room
        /// its container gives.
        themed field max_width, default |this| this.sizes().width
    );

    /// Sets the calendar's language and first day of the week.
    pub fn with_locale(mut self, locale: CalendarLocale) -> Self {
        self.set_locale(locale);
        self
    }

    /// Changes the calendar's language and first day of the week
    /// (the range date field passes the layout context's). A calendar
    /// chosen with [`with_calendar`](Self::with_calendar) and a first day
    /// chosen with [`with_first_weekday`](Self::with_first_weekday) are kept.
    pub fn set_locale(&mut self, mut locale: CalendarLocale) {
        let calendar = self.explicit_calendar.unwrap_or(locale.calendar);
        if let Some(first) = self.explicit_first_weekday {
            locale.first_weekday = first;
        }
        locale.set_calendar(self.rules.calendar);
        if self.locale != locale {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
            self.locale = locale;
        }
        self.apply_calendar(calendar);
    }

    /// Month title in the locale's `month_year_pattern`, as in
    /// `Md3DatePicker::title` ("October 2026", "2026年10月").
    fn month_title(&self) -> String {
        DateFormat::month_year(&self.locale)
            .format(self.rules.calendar.month_start(self.year, self.month))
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

    /// Displayed month, as `(year, month)` of the calendar system.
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
            let s = self.rules.clamp(s);
            (self.year, self.month) = self.rules.month_of(s);
            self.focus_date = s;
        }
    }

    /// Changes the displayed month (of the calendar system) without
    /// calling callbacks; kept inside the bounds.
    pub fn set_month(&mut self, year: i32, month: u8) {
        let month = month.clamp(1, self.rules.months_in_year(year));
        self.show_date(self.rules.calendar.month_start(year, month));
    }

    /// Shows the month of `date` (kept inside the bounds) without calling
    /// callbacks, with the keyboard on its first allowed day.
    pub fn show_date(&mut self, date: CalendarDate) {
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        let date = self.rules.clamp(date);
        (self.year, self.month) = self.rules.month_of(date);
        self.focus_date = self
            .rules
            .day_in_month(self.year, self.month, 1)
            .unwrap_or(date);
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

    /// Margin on each side of the day grid of a picker `width` dp wide.
    fn grid_margin(&self, width: f32) -> f32 {
        let touch = self.metrics.components().touch_target;
        super::day_grid_margin(width, touch, self.sizes().padding)
    }

    fn cell_width(&self, rect: LayoutRect) -> f32 {
        ((rect.width - 2.0 * self.grid_margin(rect.width)) / 7.0).max(0.0)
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
                rect.x + self.grid_margin(rect.width) + self.visual_column(index % 7) as f32 * w,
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
            rect.x + rect.width - self.grid_margin(rect.width) - touch * 2.0,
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

    /// The 42 cells of the grid: `(index, date, in the displayed month)`.
    /// The days of the neighbouring months are shown and can be chosen, as
    /// in `Md3DatePicker`. Pure grid (without mounting an `Md3DatePicker`
    /// of 44 ids and without a `Vec`).
    fn month_cells(&self) -> impl Iterator<Item = (usize, CalendarDate, bool)> {
        let grid = self
            .rules
            .grid(self.year, self.month, self.locale.first_weekday);
        grid.cells
            .into_iter()
            .zip(grid.is_current_month)
            .enumerate()
            .map(|(i, (date, current))| (i, date, current))
    }

    fn cell_index(&self, date: CalendarDate) -> Option<usize> {
        self.month_cells()
            .find(|(_, d, _)| key_of(*d) == key_of(date))
            .map(|(i, _, _)| i)
    }

    /// The previous or next month may be shown.
    pub fn can_step_month(&self, forward: bool) -> bool {
        self.rules
            .step_month(self.year, self.month, if forward { 1 } else { -1 })
            .is_some()
    }

    fn hit(&self, rect: LayoutRect, x: f32, y: f32) -> Option<Hit> {
        if self.previous_rect(rect).contains_point(x, y) {
            return Some(Hit::Previous);
        }
        if self.next_rect(rect).contains_point(x, y) {
            return Some(Hit::Next);
        }
        self.month_cells()
            .find(|(i, _, _)| {
                self.day_bounds(rect, *i)
                    .is_some_and(|r| r.contains_point(x, y))
            })
            .map(|(i, _, _)| Hit::Day(i))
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
        // A day that cannot be chosen is not taken.
        if !self.rules.allows(date) {
            return EventResponse::Consumed;
        }
        self.focus_date = date;
        (self.year, self.month) = self.rules.month_of(date);
        let across = self.allow_unavailable_in_range;
        match (self.start, self.end) {
            // An end across an unavailable day starts a new range instead.
            (Some(s), None)
                if key_of(date) >= key_of(s)
                    && (across || !self.rules.limits.crosses_unavailable(s, date)) =>
            {
                self.end = Some(date)
            }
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

    /// Shows the month `delta` months away, in the calendar system; stops
    /// at the earliest and latest months that may be shown.
    fn shift_month(&mut self, delta: i64, by_user: bool) -> EventResponse {
        let Some((year, month)) = self.rules.step_month(self.year, self.month, delta) else {
            return EventResponse::Consumed;
        };
        (self.year, self.month) = (year, month);
        let day = self.rules.day_of(self.focus_date);
        self.focus_date = self
            .rules
            .day_in_month(year, month, day)
            .unwrap_or_else(|| {
                self.rules
                    .clamp(self.rules.calendar.month_start(year, month))
            });
        if by_user {
            if let Some(cb) = &self.on_month_change {
                cb(self.year, self.month);
            }
        }
        EventResponse::Consumed
    }

    /// Moves the keyboard date `days` days, skipping days that cannot be
    /// chosen (the next allowed one in the direction of the move).
    fn move_focus_date(&mut self, days: i64) -> EventResponse {
        let Some(next) = self
            .rules
            .seek(self.focus_date.add_days(days), days.signum())
        else {
            return EventResponse::Consumed;
        };
        let month = self.rules.month_of(next);
        let month_changed = month != (self.year, self.month);
        self.focus_date = next;
        if month_changed {
            (self.year, self.month) = month;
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

    /// The long form ("November 15, 2026"), as `Md3DatePicker` reads its
    /// days, not the numeric short date spelled digit by digit.
    fn day_label(&self, date: CalendarDate) -> String {
        DateFormat::long(&self.locale).format(date)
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
        if self
            .cells_fade
            .sync(md3_design::app_style::StyleSlot::DateCell, &self.style, ctx)
        {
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
        for (i, date, _) in self.month_cells() {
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
            let mix = self.day_mix(theme, i, date);
            // The instance style and the state style go over what the cell
            // paints.
            let look = iron_controls::widget_kit::style::OwnLook {
                fill,
                border: (border.a() > 0).then_some((border, 1.0)),
                elevation: md3_design::tokens::Elevation::Level0,
                radii: [day * 0.5; 4],
                content: none,
            }
            .styled(
                theme,
                md3_design::app_style::StyleSlot::DateCell,
                &self.style,
                iron_controls::widget_kit::style::VariantMode::of(off, selected),
                day,
                &mix,
            );
            let radii = look.radii;
            let (border, width) = look.border.unwrap_or((none, 0.0));
            let disc = shape(circle, inner, radii, look.fill, border, width);
            out.push(if look.elevation == md3_design::tokens::Elevation::Level0 {
                disc
            } else {
                disc.with_elevation(look.elevation)
            });
            let o = mix.layer_opacity(
                InteractionFlags {
                    hovered: self.hovered == Some(Hit::Day(i)),
                    pressed: self.pressed == Some(Hit::Day(i)),
                    focused: self.focused && key_of(self.focus_date) == key_of(date),
                }
                .opacity_with(off, &theme.state_layers()),
            );
            if o > 0.0 {
                let mut p = shape(circle, inner, radii, none, none, 0.0);
                p.state_color = state_layer(
                    mix.layer_color(if selected { s.on_primary } else { s.on_surface }),
                    o,
                );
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
        let margin = self.grid_margin(rect.width);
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
                rect.x + margin + self.visual_column(c) as f32 * cw,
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
        // Days.
        let day_style = self.metrics.type_style(TypeRole::BodyLarge);
        for (i, date, current) in self.month_cells() {
            let Some(cell) = self.day_bounds(rect, i) else {
                continue;
            };
            // The day of the month in the calendar system.
            let label = self.rules.day_of(date).to_string();
            let w = styled_text_width(&label, &day_style);
            let color = if !self.rules.allows(date) {
                iron_controls::widget_kit::expressive_support::disabled_content_with(
                    s.on_surface,
                    &theme.state_layers(),
                )
            } else if self.is_endpoint(date) {
                s.on_primary
            } else if self.in_range(date) {
                s.on_secondary_container
            } else if current {
                s.on_surface
            } else {
                // Days of the neighbouring months, quieter than the month's own but still readable.
                s.on_surface_variant
            };
            out.push(styled_label_command(
                &label,
                cell.x + (cell.width - w) * 0.5,
                cell,
                &day_style,
                self.day_mix(theme, i, date).content(ink(color)),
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
                    let date = self
                        .month_cells()
                        .find(|(c, _, _)| *c == i)
                        .map(|(_, d, _)| d);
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
                let Some((_, date, _)) = self.month_cells().find(|(c, _, _)| *c == i) else {
                    return EventResponse::Ignored;
                };
                if activate {
                    self.pick(date)
                } else {
                    self.focus_date = self.rules.clamp(date);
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
            .find(|(_, d, _)| key_of(*d) == focus)
            .and_then(|(i, _, _)| self.day_bounds(rect, i));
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

    fn tick(&mut self, dt: f32) -> bool {
        let hot = if self.cells_fade.is_styled() {
            self.hot_day()
        } else {
            None
        };
        let fading = self.cells_fade.tick(|| hot, dt);
        if fading {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        fading
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.cells_fade.set_reduced_motion(reduced);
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
        let days: Vec<AccessibleNode> = self
            .month_cells()
            .filter_map(|(i, date, _)| {
                let cell_id = self.cell_ids.get(i).copied()?;
                // A day that cannot be chosen is reported disabled.
                let disabled = self.disabled || !self.rules.allows(date);
                let bounds = self.day_bounds(rect, i)?.intersect(rect);
                let mut node = AccessibleNode::new(cell_id, AccessibilityRole::GridCell, bounds)
                    .with_label(self.day_label(date))
                    .with_description(
                        (self.today.map(key_of) == Some(key_of(date)))
                            .then(|| self.locale.today_label.clone()),
                    )
                    .with_focusable(!disabled)
                    .with_disabled(disabled);
                node.selected = Some(self.is_endpoint(date) || self.in_range(date));
                Some(node)
            })
            .collect();
        // Reading order: the month arrows, then the days.
        let mut nodes = Vec::with_capacity(days.len() + 2);
        for (id, r, label, forward) in [
            (
                self.previous_id,
                self.previous_rect(rect),
                self.locale.previous_month_label.clone(),
                false,
            ),
            (
                self.next_id,
                self.next_rect(rect),
                self.locale.next_month_label.clone(),
                true,
            ),
        ] {
            // An arrow at the earliest or latest month is disabled.
            let disabled = self.disabled || !self.can_step_month(forward);
            nodes.push(
                AccessibleNode::new(id, AccessibilityRole::Button, r)
                    .within(rect)
                    .with_label(label)
                    .with_focusable(!disabled)
                    .with_disabled(disabled),
            );
        }
        nodes.extend(days);
        nodes
    }
}
