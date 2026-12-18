//! Structure of `Md3TimePicker`, selection callback, debug output, equality and default.

use super::*;
use iron_engine_core::core::dirty::Retained;

/// Time selection callback: `(hours, minutes, is PM)`.
pub type TimeSelectedCallback = Arc<dyn Fn(u32, u32, bool)>;

/// Analog time picker with a polar trigonometric dial.
///
/// Optional 24 h mode ([`with_24h`](Md3TimePicker::with_24h)),
/// optional numbers on the dial ([`with_dial_numbers`](Md3TimePicker::with_dial_numbers)),
/// dragging on the dial, mode labels via `UiStrings` and virtual accessible
/// nodes for hour, minute and period.
#[derive(Clone)]
pub struct Md3TimePicker {
    /// The widest the picker gets.
    pub(super) max_width: iron_engine_core::css::MaxWidth,
    pub(super) metrics: UiMetrics,
    /// Whether the picker has focus.
    pub is_focused: bool,
    /// Widget identifier.
    pub id: WidgetId,
    /// Selected hours.
    pub hours: u32,
    /// Selected minutes, from 0 to 59.
    pub minutes: u32,
    /// Whether the period is PM.
    pub is_pm: bool,
    /// Dial mode: hours or minutes.
    pub mode: DialMode,
    /// Callback invoked when a time is selected: `(hours, minutes, is PM)`.
    pub on_time_selected: Option<TimeSelectedCallback>,
    pub(super) strings: &'static UiStrings,
    /// Disabled: ignores pointer and keyboard.
    pub(super) disabled: bool,
    pub(super) disabled_bind: Option<Bind<bool>>,
    /// Shows and edits the time as 0 to 23 (no AM/PM).
    pub(super) h24: bool,
    /// Draws the numbers on the dial.
    pub(super) dial_numbers: bool,
    /// Pointer pressed on the dial.
    pub(super) pressed: bool,
    /// There was a drag since the PointerDown.
    pub(super) dragged: bool,
    /// Swallows the Click that follows the end of a drag.
    pub(super) swallow_click: bool,
    /// Ids of the virtual nodes: hour, minute, period.
    pub(super) part_ids: [WidgetId; 3],
    /// Retained layout: marks and the record of the last layout.
    pub(super) retained: Retained,
    /// Layout key of the last layout: `hours`, `minutes`, `is_pm` and `mode` are
    /// public fields, so a change made behind the widget's back shows up as a
    /// different key.
    pub(super) keyed: std::cell::Cell<u64>,
    /// What the last layout saw of the public fields that are drawn
    /// (the layout key and the focus).
    pub(super) painted: crate::pickers_family::PaintKey,
    /// Earliest and latest times and the minute step.
    pub(super) limits: crate::pickers_family::limits::TimeLimits,
}

impl std::fmt::Debug for Md3TimePicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3TimePicker")
            .field("id", &self.id)
            .field("hours", &self.hours)
            .field("minutes", &self.minutes)
            .field("is_pm", &self.is_pm)
            .field("mode", &self.mode)
            .field("h24", &self.h24)
            .finish()
    }
}

impl PartialEq for Md3TimePicker {
    fn eq(&self, other: &Self) -> bool {
        self.hours == other.hours
            && self.minutes == other.minutes
            && self.is_pm == other.is_pm
            && self.mode == other.mode
            && self.h24 == other.h24
    }
}

impl Default for Md3TimePicker {
    fn default() -> Self {
        Self::new(10, 30, false)
    }
}
