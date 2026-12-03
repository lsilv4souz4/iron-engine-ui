//! Structure of `Md3DatePicker`, debug output, equality and default.

use super::*;
use iron_engine_core::core::dirty::Retained;

/// Gregorian 42-cell date picker driven by the CalendarEngine.
///
/// Language, first day of the week and "today" are injected
/// (`with_locale`, `with_today`); `Default` selects no date.
#[derive(Clone)]
pub struct Md3DatePicker {
    /// The widest the picker gets.
    pub(super) max_width: iron_engine_core::css::MaxWidth,
    pub(super) metrics: UiMetrics,
    pub(super) cell_ids: [WidgetId; 44],
    /// Whether the picker has focus.
    pub is_focused: bool,
    /// Widget identifier.
    pub id: WidgetId,
    /// Displayed year.
    pub year: i32,
    /// Displayed month, from 1 to 12.
    pub month: u8,
    /// Selected date, if any.
    pub selected_date: Option<CalendarDate>,
    /// Callback invoked when a date is selected.
    pub on_date_selected: Option<Arc<dyn Fn(CalendarDate)>>,
    /// Today's date in the app's time zone, marked with an outline on the grid.
    pub today: Option<CalendarDate>,
    /// Language and calendar rules used on the grid.
    pub locale: CalendarLocale,
    /// Date with keyboard focus (APG date picker), separate from the
    /// selected one; arrows move only the focus, Enter/Space select.
    pub(super) focused_date: Option<CalendarDate>,
    /// Disabled: ignores pointer and keyboard.
    pub(super) disabled: bool,
    pub(super) disabled_bind: Option<Bind<bool>>,
    /// Visible grid: days, years or months (title shortcuts, as in MD3).
    pub(super) view: DatePickerView,
    /// Years offered on the year grid (inclusive).
    pub(super) year_range: (i32, i32),
    pub(super) year_ids: Vec<WidgetId>,
    pub(super) month_ids: [WidgetId; 12],
    pub(super) title_id: WidgetId,
    /// Year chosen on the year grid, not yet applied (only when the month is chosen).
    pub(super) pending_year: i32,
    pub(super) focused_year: i32,
    pub(super) focused_month: u8,
    /// First visible row of the year grid (scrolling by rows).
    pub(super) year_first_row: usize,
    /// Rows that fit on the year grid (updated on every event with the rectangle).
    pub(super) year_visible_rows: usize,
    /// Retained layout: marks and the record of the last layout.
    pub(super) retained: Retained,
    /// Layout key of the last layout: `year`, `month` and `locale` are public
    /// fields, so a change made behind the widget's back shows up as a different key.
    pub(super) keyed: std::cell::Cell<u64>,
    /// What the last layout saw of the public fields that are drawn
    /// (see `Md3DatePicker::paint_key`).
    pub(super) painted: crate::pickers_family::PaintKey,
    /// Text direction of the last layout. In RTL the day grid and the
    /// weekday headers run from the right, and Left/Right swap.
    pub(super) rtl: bool,
}

/// Grid shown by [`Md3DatePicker`]. Tapping the title toggles between days
/// and years; choosing a year opens the months; choosing a month returns to the days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DatePickerView {
    /// Day grid of the displayed month (default).
    #[default]
    Days,
    /// Year grid, 3 columns, scrollable.
    Years,
    /// Month grid, 3 × 4.
    Months,
}

impl std::fmt::Debug for Md3DatePicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3DatePicker")
            .field("id", &self.id)
            .field("year", &self.year)
            .field("month", &self.month)
            .field("selected_date", &self.selected_date)
            .field("today", &self.today)
            .field("view", &self.view)
            .finish()
    }
}

impl PartialEq for Md3DatePicker {
    fn eq(&self, other: &Self) -> bool {
        self.year == other.year
            && self.month == other.month
            && self.selected_date == other.selected_date
            && self.today == other.today
            && self.locale == other.locale
            && self.view == other.view
            && self.year_range == other.year_range
    }
}

impl Default for Md3DatePicker {
    /// Current month (system UTC), with no selection and no fixed "today".
    fn default() -> Self {
        let now = utc_today();
        Self::new(now.year, now.month)
    }
}
