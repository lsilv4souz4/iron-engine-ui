//! Implementation of `Md3TimePicker`: construction and configuration.

use super::*;
use iron_engine_core::core::dirty::Retained;

impl Md3TimePicker {
    /// Creates a time picker with `hours`, `minutes` and period.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(hours: u32, minutes: u32, is_pm: bool) -> Self {
        Self {
            max_width: iron_engine_core::css::MaxWidth::dp(320.0),
            metrics: UiMetrics::default(),
            id: WidgetId::next(),
            hours: hours.clamp(1, 12),
            is_focused: false,
            minutes: minutes.clamp(0, 59),
            is_pm,
            mode: DialMode::Hours,
            on_time_selected: None,
            strings: UiStrings::of(Locale::default()),
            disabled: false,
            disabled_bind: None,
            h24: false,
            dial_numbers: false,
            pressed: false,
            dragged: false,
            swallow_click: false,
            part_ids: [WidgetId::next(), WidgetId::next(), WidgetId::next()],
            retained: Retained::new(),
            keyed: std::cell::Cell::new(0),
            painted: Default::default(),
            limits: crate::pickers_family::limits::TimeLimits::default(),
        }
    }

    with_id_builder!();
    crate::pickers_family::limits::time_limits_builders!();

    fn update_time_limits(
        &mut self,
        change: impl FnOnce(&mut crate::pickers_family::limits::TimeLimits),
    ) {
        change(&mut self.limits);
        self.apply_time_limits();
    }

    fn read_time_limits(&self) -> crate::pickers_family::limits::TimeLimits {
        self.limits
    }

    /// Moves the time to the nearest one the limits allow (the same rule as
    /// `Md3TimeWheel`: minutes rounded down to the step, then kept between
    /// the earliest and latest times).
    pub(super) fn apply_time_limits(&mut self) {
        let (hours, minutes) = self.limits.clamp(self.hours_24(), self.minutes);
        self.set_hours_24(hours);
        self.minutes = minutes;
    }

    with_max_width_builder!(
        /// The widest the picker gets, in dp. The default is 320;
        /// `None` lets it take all the room its container gives.
        field max_width
    );

    /// Changes the hour (1 to 12), clamped to the dial range.
    pub fn set_hours(&mut self, hours: u32) {
        self.hours = hours.clamp(1, 12);
    }

    /// Changes the hour (builder).
    pub fn with_hours(mut self, hours: u32) -> Self {
        self.set_hours(hours);
        self
    }

    /// Changes the minutes (0 to 59).
    pub fn set_minutes(&mut self, minutes: u32) {
        self.minutes = minutes.clamp(0, 59);
    }

    /// Changes the minutes (builder).
    pub fn with_minutes(mut self, minutes: u32) -> Self {
        self.set_minutes(minutes);
        self
    }

    /// Changes the period (`true` = PM).
    pub fn set_is_pm(&mut self, is_pm: bool) {
        self.is_pm = is_pm;
    }

    /// Changes the period (builder).
    pub fn with_is_pm(mut self, is_pm: bool) -> Self {
        self.set_is_pm(is_pm);
        self
    }

    /// Changes the dial mode (hours or minutes).
    pub fn set_mode(&mut self, mode: DialMode) {
        self.mode = mode;
    }

    /// Changes the dial mode (builder).
    pub fn with_mode(mut self, mode: DialMode) -> Self {
        self.set_mode(mode);
        self
    }

    /// 24 h mode: shows 00 to 23 without AM/PM and uses an inner ring for 12 to 23.
    /// The callback still receives `(hour 1-12, minutes, is_pm)`; use
    /// [`hours_24`](Self::hours_24) for the hour as 0 to 23.
    pub fn with_24h(mut self, h24: bool) -> Self {
        self.h24 = h24;
        self
    }

    /// Switches the 24 h mode (see [`with_24h`](Self::with_24h)),
    /// keeping the time; does not call the callback.
    pub fn set_24h(&mut self, h24: bool) {
        if h24 != self.h24 {
            self.h24 = h24;
            self.retained
                .mark(iron_engine_core::core::dirty::Dirty::ALL);
        }
    }

    /// 24 h mode active.
    pub fn is_24h(&self) -> bool {
        self.h24
    }

    /// Draws the numbers (hours, or minutes in steps of 5) on the dial.
    pub fn with_dial_numbers(mut self, show: bool) -> Self {
        self.dial_numbers = show;
        self
    }

    /// Hour as 0 to 23.
    pub fn hours_24(&self) -> u32 {
        self.hours % 12 + if self.is_pm { 12 } else { 0 }
    }

    /// Changes the hour from 0 to 23 (adjusts `hours` and `is_pm`).
    pub fn set_hours_24(&mut self, hours: u32) {
        let h = hours % 24;
        self.is_pm = h >= 12;
        self.hours = match h % 12 {
            0 => 12,
            v => v,
        };
    }

    /// Sets the callback invoked with `(hours, minutes, is PM)`.
    pub fn with_on_time_selected(mut self, cb: impl Fn(u32, u32, bool) + 'static) -> Self {
        self.on_time_selected = Some(Arc::new(cb));
        self
    }

    with_disabled_prop_builder!(
        /// Disabled: the clock does not respond to pointer or keyboard. Accepts a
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

    /// Alias of [`with_on_time_selected`](Self::with_on_time_selected) (naming convention).
    pub fn with_on_change(self, cb: impl Fn(u32, u32, bool) + 'static) -> Self {
        self.with_on_time_selected(cb)
    }

    /// Angle of the dial hand for the current value.
    pub fn hand_angle(&self) -> f32 {
        match self.mode {
            DialMode::Hours => TimeDialEngine::angle_from_value(self.hours, DialMode::Hours),
            DialMode::Minutes => TimeDialEngine::angle_from_value(self.minutes, DialMode::Minutes),
        }
    }
}
