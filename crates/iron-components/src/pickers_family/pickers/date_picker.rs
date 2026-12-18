//! Structure of `Md3DatePicker`, debug output, equality and default.

use super::*;
use iron_engine_core::core::dirty::Retained;
use iron_engine_core::locale::{Locale, UiStrings};

/// 42-cell date picker, in any calendar system (Gregorian by default).
///
/// The value is always a Gregorian [`CalendarDate`]; `year` and `month` are
/// the displayed month in the picker's calendar system
/// ([`with_calendar`](Self::with_calendar)).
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
    /// Displayed year, in the calendar system.
    pub year: i32,
    /// Displayed month, from 1, in the calendar system.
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
    /// Calendar system, limits and year range: what may be shown and chosen.
    pub(super) rules: DateRules,
    /// Calendar system chosen with `with_calendar`; `None` follows the locale.
    pub(super) explicit_calendar: Option<md3_design::motion::CalendarKind>,
    /// First day of the week chosen with `with_first_weekday`, over the locale's.
    pub(super) explicit_first_weekday: Option<u8>,
    /// Picking on the calendar or typing the date.
    pub(super) mode: DatePickerMode,
    /// The pencil button that switches the mode is shown.
    pub(super) mode_toggle: bool,
    /// Text typed in the input mode.
    pub(super) typed: String,
    /// Why the typed text was not taken (`None`: no error).
    pub(super) typed_error: Option<TypedDateError>,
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
    /// Explicit changes over the theme's `DateCell` slot, which the day
    /// cells follow.
    pub(super) style: iron_controls::widget_kit::style::StyleOverride,
    /// Change between the styles of two interaction states, per day cell
    /// (keyed by the index in the 42-cell grid).
    pub(super) cells_fade: iron_controls::widget_kit::state_fade::ItemFade<usize>,
    /// The day cell under the pointer, read only by the style of the
    /// hovered state.
    pub(super) hover_cell: Option<usize>,
}

/// How [`Md3DatePicker`] takes the date: picking it on the calendar or
/// typing it, switched by the pencil button of the header (MD3 modal date
/// picker) when [`with_mode_toggle`](Md3DatePicker::with_mode_toggle) is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DatePickerMode {
    /// The calendar grid (default).
    #[default]
    Calendar,
    /// A text box that reads the date in the locale's short format.
    Input,
}

/// Why a date typed in [`DatePickerMode::Input`] was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TypedDateError {
    /// The text is not a date in the locale's short format.
    Format,
    /// The date is outside the limits.
    Limits(crate::pickers_family::limits::DateLimitError),
}

impl TypedDateError {
    /// The reason in the language of `locale` (`date_format_invalid`, or the
    /// reason of the limits).
    pub fn to_string_in(&self, locale: Locale) -> String {
        match self {
            Self::Format => UiStrings::of(locale).date_format_invalid.to_owned(),
            Self::Limits(reason) => reason.to_string_in(locale),
        }
    }
}

impl std::fmt::Display for TypedDateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for TypedDateError {}

/// Grid shown by [`Md3DatePicker`]. Tapping the title toggles between days
/// and years; choosing a year opens the months; choosing a month returns to the days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DatePickerView {
    /// Day grid of the displayed month (default).
    #[default]
    Days,
    /// Year grid, 3 columns, scrollable.
    Years,
    /// Month grid, three columns, one cell per month of the year (13 in a
    /// Hebrew leap year).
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
            && self.rules == other.rules
            && self.mode == other.mode
    }
}

impl Default for Md3DatePicker {
    /// Current month (system UTC), with no selection and no fixed "today".
    fn default() -> Self {
        let now = utc_today();
        Self::new(now.year, now.month)
    }
}
