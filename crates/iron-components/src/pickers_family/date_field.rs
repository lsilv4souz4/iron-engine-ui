//! Date and time fields with a popover picker.
//!
//! [`Md3DateField`] and [`Md3TimeField`] are an [`Md3TextField`] with an icon
//! (calendar or clock) that opens an [`Md3Popover`] with the picker. The chosen
//! value fills the field in the format of the interface language (short date
//! of the [`CalendarLocale`]; 12 h time only in US English) and the typed
//! text is read back in the same format. [`PickerStyle`] chooses between the
//! classic picker (calendar or clock face) and the wheel.

use iron_engine_core::core::keyboard::vk;
use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::graph::{DisposableSubscription, Signal};
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::FlexContainer;
use iron_engine_core::core::widget::{EventResponse, Widget, WidgetId};
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{
    CalendarLocale, DateFormat, DateOrder, HourCycle, Locale, UiStrings,
};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::motion::{CalendarDate, CalendarKind};
use md3_icons::Md3IconPaths;

use crate::pickers_family::limits::{
    calendar_view_builders, date_limits_builders, time_limits_builders, CalendarView,
    CalendarViewChange, DateLimitError, DateLimits, TimeLimitError, TimeLimits,
};
use crate::pickers_family::pickers::DateRules;

use crate::pickers_family::date_range_picker::Md3DateRangePicker;
use crate::pickers_family::pickers::{
    utc_today, Md3DatePicker, Md3DateWheel, Md3TimePicker, Md3TimeWheel,
};
use iron_controls::inputs::{Md3TextField, TrailingAction};
use iron_controls::observer::StateObserver;
use iron_controls::popover::{Md3Popover, PopoverController, PopoverTrigger};

/// Style of the picker that the icon opens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PickerStyle {
    /// Calendar (date) or clock face (time), as in Material 3.
    #[default]
    Classic,
    /// Spinning wheel, one column per part (day, month, year; hour, minute).
    Wheel,
}

type DateCallback = Rc<RefCell<Option<Rc<dyn Fn(CalendarDate)>>>>;

/// Retained contract of the fields that put a popover around an
/// [`Md3TextField`] (date, time, range and color fields).
///
/// The text field only marks `TICK` and its `layout` is not retained, so the
/// wrapper answers for it: its own marks (events, setters, the signals it
/// watches) plus a key of what the field's layout reads (`label`, support or
/// error text, `max_length`), checked again every time the field is asked
/// whether it is clean. A field with an open (or still fading) popover is never
/// clean or idle: the popover lays out its own frame on every pass.
#[derive(Debug)]
pub(crate) struct FieldRetained {
    retained: Retained,
    keyed: std::cell::Cell<u64>,
    /// The last `tick` of the field reported motion.
    active: bool,
    watched: Vec<DisposableSubscription>,
}

impl FieldRetained {
    pub(crate) fn new() -> Self {
        Self {
            retained: Retained::new(),
            keyed: std::cell::Cell::new(0),
            active: false,
            watched: Vec::new(),
        }
    }

    /// Marks the field whenever `signal` is written (it feeds the text field or
    /// its error text, which only reach the screen through a tick or a layout).
    pub(crate) fn watch<T: 'static>(&mut self, signal: Signal<T>) {
        let flags = self.retained.handle();
        self.watched.push(signal.subscribe_disposable(move || {
            flags.mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }));
    }

    pub(crate) fn mark(&self, kinds: Dirty) {
        self.retained.mark(kinds);
    }

    pub(crate) fn flags(&self) -> &DirtyFlags {
        self.retained.flags()
    }

    /// What the text field's layout reads that is not in the layout context.
    fn key(field: &Md3TextField) -> u64 {
        iron_engine_core::layout::layout_key(&(
            &field.shown_label(),
            field.support_text(),
            field.is_invalid(),
            field.max_length(),
        ))
    }

    pub(crate) fn clean(&self, popover: &Md3Popover<Md3TextField>) -> bool {
        self.retained.is_clean()
            && !popover.visible()
            && self.keyed.get() == Self::key(popover.anchor())
    }

    pub(crate) fn idle(&self, popover: &Md3Popover<Md3TextField>) -> bool {
        !self.retained.flags().needs_tick()
            && !self.active
            && !popover.visible()
            && !popover.anchor().is_focused()
    }

    /// Records the result of `tick` and passes it on.
    pub(crate) fn track(&mut self, active: bool) -> bool {
        self.active = active;
        active
    }

    /// `popover.layout`, skipped when nothing changed. The style is only a
    /// token (the node's real style belongs to the text field): the context,
    /// which holds the metrics and the locale, and the key decide.
    pub(crate) fn layout(
        &mut self,
        popover: &mut Md3Popover<Md3TextField>,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        if popover.visible() {
            return popover.laid_out(engine, ctx);
        }
        let key = Self::key(popover.anchor());
        self.keyed.set(key);
        let style = iron_engine_core::css::flexbox::FlexDivStyle::col();
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = popover.laid_out(engine, ctx);
        self.retained.record(engine, start, node, ctx, &style, key)
    }
}

type TimeCallback = Rc<RefCell<Option<Rc<dyn Fn(u32, u32)>>>>;

/// The time limits of a time field, shared with its picker.
type SharedTimeLimits = Rc<RefCell<TimeLimits>>;

/// The shared forwarding ([`popover_field_widget`]) plus the painting, the
/// tick and the events of the date, time and range fields: Alt+Down on the
/// field opens the picker, as in the color field.
macro_rules! delegate_popover {
    () => {
        popover_field_widget!();
        fn render(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<GpuPrimitiveInstance>,
        ) {
            self.popover.render(rect, clip, theme, out);
        }
        fn tick(&mut self, dt: f32) -> bool {
            let active = iron_engine_core::core::widget::tick_child(&mut self.popover, dt);
            self.marks.track(active)
        }
        fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
            // Typing, focus, hover and the popover all live inside the popover.
            self.marks.mark(Dirty::PAINT | Dirty::TEXT);
            if open_key(event) {
                self.open_picker();
                return EventResponse::Consumed;
            }
            let response = self.popover.handle_event(event, rect);
            if is_commit(event) {
                // Typed text that reads as no value is an error of the user's hand.
                let was_invalid = self.invalid.try_get().flatten().is_some();
                self.commit_typed();
                iron_controls::widget_kit::feedback::validated(
                    was_invalid,
                    self.invalid.try_get().flatten().is_some(),
                );
            }
            response
        }
        fn dispatch_event_to_target(
            &mut self,
            target: WidgetId,
            event: &DomEvent,
            rect: LayoutRect,
        ) -> EventResponse {
            self.marks.mark(Dirty::PAINT | Dirty::TEXT);
            let on_field = target == self.popover.id();
            if on_field && open_key(event) {
                self.open_picker();
                return EventResponse::Consumed;
            }
            let response = self.popover.dispatch_event_to_target(target, event, rect);
            if on_field && is_commit(event) {
                // Typed text that reads as no value is an error of the user's hand.
                let was_invalid = self.invalid.try_get().flatten().is_some();
                self.commit_typed();
                iron_controls::widget_kit::feedback::validated(
                    was_invalid,
                    self.invalid.try_get().flatten().is_some(),
                );
            }
            response
        }
    };
}

/// Alt+Down on the field opens the picker (as in the color field).
fn open_key(event: &DomEvent) -> bool {
    matches!(event.kind, DomEventKind::KeyDown { alt: true, .. })
        && KeyCode::from_event(event) == Some(KeyCode::ArrowDown)
}

type ClearCallback = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// Calls the clear callback, if any.
fn report_clear(on_clear: &ClearCallback) {
    let callback = on_clear.borrow().clone();
    if let Some(cb) = callback {
        cb();
    }
}

/// What the typed text means for the value of a field.
///
/// While the user types, a value is taken only once the text is whole (its
/// last field can no longer grow into another value: a four-digit year, two
/// minute digits, the AM/PM of a 12-hour clock). Before that it is
/// `Pending`: no error and no report. A commit (Enter, blur, a value set by
/// assistive technology) takes any value the format reads, such as
/// "5/2/24".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Typed<T> {
    /// The field was emptied.
    Empty,
    /// A whole value (or any readable value on commit).
    Value(T),
    /// Readable, but still being typed.
    Pending,
    /// Not a value in the format.
    Invalid,
    /// A whole value the limits do not allow.
    Rejected(LimitIssue),
}

/// Why the limits of a field do not allow a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LimitIssue {
    /// A date the date limits (or the year range) do not allow.
    Date(DateLimitError),
    /// A time the time limits do not allow.
    Time(TimeLimitError),
}

impl LimitIssue {
    /// The reason in the language of `strings`.
    fn message(self, strings: &UiStrings) -> &'static str {
        match self {
            Self::Date(reason) => reason.text(strings),
            Self::Time(reason) => reason.text(strings),
        }
    }
}

/// The text is committed: Enter, the field losing focus, or a value set at once
/// by assistive technology.
fn is_commit(event: &DomEvent) -> bool {
    matches!(
        event.kind,
        DomEventKind::Blur
            | DomEventKind::AccessibilitySetValue(_)
            | DomEventKind::KeyDown {
                key_code: vk::Enter,
                ctrl: false,
                alt: false,
                ..
            }
    )
}

/// Why the text of a field is not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldIssue {
    /// Not a value in the format: the error shows the expected format.
    Format,
    /// A value the limits do not allow: the error says why.
    Limits(LimitIssue),
}

impl FieldIssue {
    /// The error text under the field: `hint` for a text the format does
    /// not read, the reason for a date the limits do not allow.
    fn message(self, hint: impl FnOnce() -> String, strings: &UiStrings) -> String {
        match self {
            Self::Format => hint(),
            Self::Limits(reason) => reason.message(strings).to_owned(),
        }
    }
}

/// The date rules of a date field, shared with its picker: calendar
/// system, limits, year range, first day of the week and, for a range,
/// whether it may span unavailable days.
#[derive(Debug, Clone, Default)]
struct FieldRules {
    rules: DateRules,
    first_weekday: Option<u8>,
    allow_unavailable_in_range: bool,
}

impl FieldRules {
    /// Applies one calendar setting of the field.
    fn apply(&mut self, change: CalendarViewChange) {
        match change {
            CalendarViewChange::YearRange(range) => self.rules.year_range = range,
            CalendarViewChange::Calendar(calendar) => self.rules.calendar = calendar,
            CalendarViewChange::FirstWeekday(first) => self.first_weekday = Some(first),
        }
    }

    /// The calendar settings in effect: the first day of the week falls
    /// back to the locale's.
    fn view(&self, calendar: &CalendarLocale) -> CalendarView {
        CalendarView {
            calendar: self.rules.calendar,
            year_range: self.rules.year_range,
            first_weekday: self.first_weekday.unwrap_or(calendar.first_weekday),
        }
    }

    /// Gives the rules to a date picker: the limits, the year range, the
    /// calendar system and the first day of the week (the date is then
    /// kept inside them).
    fn give_to_picker(&self, p: &mut Md3DatePicker) {
        p.set_date_limits(self.rules.limits.clone());
        let (min, max) = self.rules.year_range;
        p.set_year_range(min, max);
        p.set_calendar(self.rules.calendar);
        if let Some(first) = self.first_weekday {
            p.set_first_weekday(first);
        }
    }
}

type SharedRules = Rc<RefCell<FieldRules>>;

/// Applies `typed` to the field's `value` and error flag. The value changes,
/// and `report` is called, only for a new whole value (`Some`) or for the
/// clear (`None`): half-typed text reports nothing.
fn apply_typed<T: Copy + PartialEq + 'static>(
    typed: Typed<T>,
    value: Signal<Option<T>>,
    invalid: Signal<Option<FieldIssue>>,
    report: impl Fn(Option<T>),
) {
    let current = value.try_get().flatten();
    match typed {
        Typed::Invalid => invalid.set(Some(FieldIssue::Format)),
        Typed::Rejected(reason) => invalid.set(Some(FieldIssue::Limits(reason))),
        Typed::Pending => invalid.set(None),
        Typed::Empty => {
            invalid.set(None);
            if current.is_some() {
                value.set(None);
                report(None);
            }
        }
        Typed::Value(v) => {
            invalid.set(None);
            if current != Some(v) {
                value.set(Some(v));
                report(Some(v));
            }
        }
    }
}

/// The last field of a typed short date can no longer grow into another
/// date in the locale's order: a two-digit day in year-month-day order; a
/// four-digit Gregorian year; in a calendar system with other years (the
/// era years of the ROC and Japanese calendars, "115" or "8"; the Hebrew
/// or Islamic years), a year no further digit turns into another date the
/// field's bounds allow (the year range and the earliest and latest dates).
fn typed_date_complete(calendar: &CalendarLocale, rules: &DateRules, typed: &str) -> bool {
    let typed = typed.trim();
    let last = typed
        .rsplit([calendar.date_separator, '/', '-', '.', ' '])
        .find(|part| !part.is_empty())
        .unwrap_or("");
    match calendar.date_order {
        DateOrder::YearMonthDay => last.len() == 2,
        _ if calendar.calendar == CalendarKind::Gregorian => last.len() == 4,
        DateOrder::DayMonthYear | DateOrder::MonthDayYear => {
            let format = DateFormat::short(calendar);
            let (lo, hi) = rules.bounds();
            format.parse(typed).is_some()
                && !('0'..='9').any(|digit| {
                    format
                        .parse(&format!("{typed}{digit}"))
                        .is_some_and(|d| (lo..=hi).contains(&d))
                })
        }
    }
}

/// Reads a typed date (see [`Typed`]): a whole date the rules do not
/// allow is rejected with the reason.
fn read_date(
    calendar: &CalendarLocale,
    rules: &DateRules,
    typed: &str,
    commit: bool,
) -> Typed<CalendarDate> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Typed::Empty;
    }
    match DateFormat::short(calendar).parse(typed) {
        None => Typed::Invalid,
        Some(d) if commit || typed_date_complete(calendar, rules, typed) => match rules.reason(d) {
            Some(reason) => Typed::Rejected(LimitIssue::Date(reason)),
            None => Typed::Value(d),
        },
        Some(_) => Typed::Pending,
    }
}

/// A typed time is whole: two minute digits and, on a 12-hour clock, the
/// AM/PM (or an hour that only a 24-hour clock has).
fn typed_time_complete(locale: Locale, typed: &str) -> bool {
    let lower = typed.trim().to_ascii_lowercase();
    let (clock, period) = match lower
        .strip_suffix("am")
        .or_else(|| lower.strip_suffix("pm"))
    {
        Some(rest) => (rest.trim(), true),
        None => (lower.as_str(), false),
    };
    let Some((hours, minutes)) = clock.split_once([':', 'h', '.']) else {
        return false;
    };
    if minutes.trim().len() != 2 {
        return false;
    }
    period
        || !uses_12h(locale)
        || hours
            .trim()
            .parse::<u32>()
            .is_ok_and(|h| !(1..=12).contains(&h))
}

/// Reads a typed time (see [`Typed`]): a whole time the limits do not
/// allow is rejected with the reason.
fn read_time(locale: Locale, limits: &TimeLimits, typed: &str, commit: bool) -> Typed<(u32, u32)> {
    if typed.trim().is_empty() {
        return Typed::Empty;
    }
    match parse_time(typed) {
        None => Typed::Invalid,
        Some((h, m)) if commit || typed_time_complete(locale, typed) => match limits.check(h, m) {
            Err(reason) => Typed::Rejected(LimitIssue::Time(reason)),
            Ok(()) => Typed::Value((h, m)),
        },
        Some(_) => Typed::Pending,
    }
}

/// Reads a typed range (see [`Typed`]): whole once its end date is. Ends
/// the rules do not allow, or a range across an unavailable day (unless
/// the field allows it), are rejected with the reason.
fn read_range(
    calendar: &CalendarLocale,
    rules: &FieldRules,
    typed: &str,
    commit: bool,
) -> Typed<(CalendarDate, CalendarDate)> {
    if typed.trim().is_empty() {
        return Typed::Empty;
    }
    match parse_range(calendar, typed) {
        None => Typed::Invalid,
        Some((start, end))
            if commit
                || split_range(typed)
                    .is_some_and(|(_, end)| typed_date_complete(calendar, &rules.rules, end)) =>
        {
            let across = !rules.allow_unavailable_in_range
                && rules.rules.limits.crosses_unavailable(start, end);
            match rules.rules.reason(start).or(rules.rules.reason(end)) {
                Some(reason) => Typed::Rejected(LimitIssue::Date(reason)),
                None if across => Typed::Rejected(LimitIssue::Date(DateLimitError::Unavailable)),
                None => Typed::Value((start, end)),
            }
        }
        Some(_) => Typed::Pending,
    }
}

/// Date field with a calendar icon that opens the picker in a popover.
///
/// ```
/// use iron_components::widgets::date_field::{Md3DateField, PickerStyle};
/// use md3_design::motion::CalendarDate;
///
/// let field = Md3DateField::new("Birth date")
///     .with_date(CalendarDate::new(1990, 5, 17))
///     .with_style(PickerStyle::Wheel);
/// assert_eq!(field.date(), Some(CalendarDate::new(1990, 5, 17)));
/// assert_eq!(field.text(), "05/17/1990");
/// ```
pub struct Md3DateField {
    popover: Md3Popover<Md3TextField>,
    controller: PopoverController,
    text: Signal<String>,
    date: Signal<Option<CalendarDate>>,
    today: Signal<CalendarDate>,
    invalid: Signal<Option<FieldIssue>>,
    calendar: Rc<RefCell<CalendarLocale>>,
    /// Calendar system, limits, year range and first day of the week,
    /// shared with the picker.
    rules: SharedRules,
    /// Changes when the rules do: the picker reads it to apply them again.
    revision: Signal<u64>,
    locale: Locale,
    style: PickerStyle,
    on_change: DateCallback,
    on_clear: ClearCallback,
    marks: FieldRetained,
}

impl std::fmt::Debug for Md3DateField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3DateField")
            .field("date", &self.date.try_get())
            .field("style", &self.style)
            .finish_non_exhaustive()
    }
}

/// Short date of the language, such as `17/05/1990` or `5/17/1990`.
fn short_date(calendar: &CalendarLocale, date: CalendarDate) -> String {
    DateFormat::short(calendar).format(date)
}

impl Md3DateField {
    iron_controls::text_input_builders!(
        delegate |this| this.popover.anchor(), mut this.popover.anchor_mut()
    );
    iron_controls::interaction_event_builders!(
        delegate |this| this.popover.anchor(), mut this.popover.anchor_mut()
    );
    iron_controls::field_status_builders!(
        delegate |this| this.popover.anchor(), mut this.popover.anchor_mut(),
        // The typed text that is not a value of this field counts at once.
        invalid this.popover.anchor().is_invalid() || this.invalid.try_get().flatten().is_some(),
        then mark_status
    );
    // The app's validators read the field's text. The field's own errors
    // (a text the format does not read, a value the limits do not allow)
    // win over theirs, as a text field's built-in rules do.
    iron_controls::field_status_builders!(
        validators delegate |this| this.popover.anchor(), mut this.popover.anchor_mut(),
        then mark_status
    );
    iron_controls::autofocus!(builders delegate |this| this.popover.anchor(), mut this.popover.anchor_mut());

    /// The field's layout is recorded by this widget: a status change lays
    /// both out again.
    fn mark_status(&mut self) {
        self.marks
            .mark(iron_controls::widget_kit::field_status::STATUS_DIRTY);
    }

    date_limits_builders!();

    fn update_date_limits(&mut self, change: impl FnOnce(&mut DateLimits)) {
        self.update_rules(|r| change(&mut r.rules.limits));
    }

    fn read_date_limits(&self) -> DateLimits {
        self.rules.borrow().rules.limits.clone()
    }

    /// Changes the rules shared with the picker and lays the picker out
    /// with them again.
    fn update_rules(&mut self, change: impl FnOnce(&mut FieldRules)) {
        change(&mut self.rules.borrow_mut());
        self.revision
            .set(self.revision.try_get().unwrap_or(0).wrapping_add(1));
        self.marks.mark(Dirty::ALL);
    }

    calendar_view_builders!();

    /// Applies one calendar setting to the field and passes it to its
    /// picker. The text of the field follows the calendar system.
    fn change_calendar_view(&mut self, change: CalendarViewChange) {
        self.update_rules(|r| r.apply(change));
        if let CalendarViewChange::Calendar(calendar) = change {
            self.calendar.borrow_mut().set_calendar(calendar);
            self.refresh_text();
        }
    }

    fn read_calendar_view(&self) -> CalendarView {
        self.rules.borrow().view(&self.calendar.borrow())
    }

    /// Writes the date again in the field's format.
    fn refresh_text(&mut self) {
        if let Some(d) = self.date.try_get().flatten() {
            self.text.set(short_date(&self.calendar.borrow(), d));
        }
    }

    /// Fixed id (for example `WidgetId::from_key`) of the field: an app
    /// that rebuilds it keeps the focus and the open picker.
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.popover.anchor_mut().id = id;
        self
    }

    /// Empty field with the label `label` and the classic picker (calendar).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>) -> Self {
        let calendar = CalendarLocale::for_locale(Locale::default());
        let text = Signal::new(String::new());
        let date = Signal::new(None);
        let invalid = Signal::new(None);
        let calendar = Rc::new(RefCell::new(calendar));
        let rules: SharedRules = Rc::default();
        let revision = Signal::new(0_u64);
        let on_change: DateCallback = Rc::default();
        let on_clear: ClearCallback = Rc::default();
        let controller = PopoverController::new();
        let field = date_text_field(
            label.into(),
            text,
            date,
            invalid,
            (calendar.clone(), rules.clone()),
            (on_change.clone(), on_clear.clone()),
            controller.clone(),
        );
        let today = Signal::new(utc_today());
        let content = date_content(
            PickerStyle::Classic,
            text,
            (date, today),
            invalid,
            (calendar.clone(), rules.clone(), revision),
            on_change.clone(),
            controller.clone(),
        );
        let mut marks = FieldRetained::new();
        marks.watch(text);
        marks.watch(invalid);
        marks.watch(date);
        Self {
            popover: date_popover(field, content, controller.clone()),
            controller,
            text,
            date,
            today,
            invalid,
            calendar,
            rules,
            revision,
            locale: Locale::default(),
            style: PickerStyle::Classic,
            on_change,
            on_clear,
            marks,
        }
    }

    /// Chooses the popover picker: calendar (default) or wheel.
    pub fn with_style(mut self, style: PickerStyle) -> Self {
        if style != self.style {
            self.style = style;
            let content = date_content(
                style,
                self.text,
                (self.date, self.today),
                self.invalid,
                (self.calendar.clone(), self.rules.clone(), self.revision),
                self.on_change.clone(),
                self.controller.clone(),
            );
            let field = std::mem::replace(self.popover.anchor_mut(), Md3TextField::new(""));
            self.popover = date_popover(field, content, self.controller.clone());
            self.marks.mark(Dirty::ALL);
        }
        self
    }

    /// Initial date.
    pub fn with_date(mut self, date: CalendarDate) -> Self {
        self.set_date(Some(date));
        self
    }

    /// Today's date in the app's time zone. The picker opens on it
    /// when the field has no date, and the calendar marks it. Default: the
    /// UTC date of the system clock (the core has no local time zone).
    pub fn with_today(self, today: CalendarDate) -> Self {
        self.set_today(today);
        self
    }

    /// Changes today's date (see [with_today](Self::with_today)),
    /// for example after midnight.
    pub fn set_today(&self, today: CalendarDate) {
        self.today.set(today);
    }

    /// Called when the user chooses a date, or types a whole one (with
    /// a four-digit year; on Enter or blur, any date the format reads).
    pub fn with_on_change(self, callback: impl Fn(CalendarDate) + 'static) -> Self {
        *self.on_change.borrow_mut() = Some(Rc::new(callback));
        self
    }

    /// Called when the user empties a field that had a date.
    pub fn with_on_clear(self, callback: impl Fn() + 'static) -> Self {
        *self.on_clear.borrow_mut() = Some(Rc::new(callback));
        self
    }

    /// Enter, blur or a value set by assistive technology takes any
    /// date the format reads.
    fn commit_typed(&mut self) {
        let typed = read_date(
            &self.calendar.borrow(),
            &self.rules.borrow().rules,
            &self.text(),
            true,
        );
        let callbacks = (self.on_change.clone(), self.on_clear.clone());
        apply_typed(typed, self.date, self.invalid, |v| {
            report_date(&callbacks, v)
        });
    }

    /// Current date, if any.
    pub fn date(&self) -> Option<CalendarDate> {
        self.date.try_get().flatten()
    }

    /// Text of the field.
    pub fn text(&self) -> String {
        self.text.try_get().unwrap_or_default()
    }

    /// Changes the date programmatically (without calling the callback).
    pub fn set_date(&mut self, date: Option<CalendarDate>) {
        let text = date.map_or_else(String::new, |d| short_date(&self.calendar.borrow(), d));
        self.date.set(date);
        self.invalid.set(None);
        self.text.set(text);
    }

    /// Opens the picker (like the icon).
    pub fn open_picker(&self) {
        self.marks.mark(Dirty::PAINT | Dirty::TEXT);
        self.controller.open();
    }

    /// The picker is open.
    pub fn is_picker_open(&self) -> bool {
        self.controller.is_open()
    }

    /// Inner text field.
    pub fn field(&self) -> &Md3TextField {
        self.popover.anchor()
    }

    /// Explicit changes over the theme's slot of the inner text field
    /// (`TextField` or `TextFieldFilled`), its interaction states included.
    pub fn field_style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        self.popover.anchor().style()
    }

    /// Per-instance style of the inner text field: what it sets replaces the
    /// theme's value for this field only.
    #[must_use]
    pub fn with_field_style(
        mut self,
        style: iron_controls::widget_kit::style::StyleOverride,
    ) -> Self {
        self.set_field_style(style);
        self
    }

    /// Changes the per-instance style of the inner text field and repaints,
    /// only if it changed.
    pub fn set_field_style(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
        if *self.field_style() != style {
            self.popover.anchor_mut().set_style(style);
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }
}

/// The text field: calendar icon and reading of the typed text.
#[cfg_attr(feature = "inspector", track_caller)]
fn date_text_field(
    label: String,
    text: Signal<String>,
    date: Signal<Option<CalendarDate>>,
    invalid: Signal<Option<FieldIssue>>,
    (calendar, rules): (Rc<RefCell<CalendarLocale>>, SharedRules),
    callbacks: (DateCallback, ClearCallback),
    controller: PopoverController,
) -> Md3TextField {
    let open_label = calendar.borrow().picker_label.clone();
    Md3TextField::new(label)
        .with_value(text)
        .with_trailing_icon(Md3IconPaths::CALENDAR_TODAY, open_label, move || {
            controller.toggle()
        })
        .with_on_change(move |typed| {
            let typed = read_date(&calendar.borrow(), &rules.borrow().rules, typed, false);
            apply_typed(typed, date, invalid, |v| report_date(&callbacks, v));
        })
}

/// Reports a typed date, or its clear.
fn report_date(callbacks: &(DateCallback, ClearCallback), value: Option<CalendarDate>) {
    match value {
        Some(d) => {
            let callback = callbacks.0.borrow().clone();
            if let Some(cb) = callback {
                cb(d);
            }
        }
        None => report_clear(&callbacks.1),
    }
}

/// Popover content: calendar or wheel, following the field's date, and
/// today's date (`dates.1`) when there is none.
#[cfg_attr(feature = "inspector", track_caller)]
fn date_content(
    style: PickerStyle,
    text: Signal<String>,
    dates: (Signal<Option<CalendarDate>>, Signal<CalendarDate>),
    invalid: Signal<Option<FieldIssue>>,
    (calendar, rules, revision): (Rc<RefCell<CalendarLocale>>, SharedRules, Signal<u64>),
    on_change: DateCallback,
    controller: PopoverController,
) -> Box<dyn Widget> {
    let (date, today) = dates;
    // Choice in the picker: stores the date and the formatted text, and reports it.
    let pick = {
        let calendar = calendar.clone();
        Rc::new(move |d: CalendarDate, close: bool| {
            date.set(Some(d));
            invalid.set(None);
            text.set(short_date(&calendar.borrow(), d));
            let callback = on_change.borrow().clone();
            if let Some(cb) = callback {
                cb(d);
            }
            if close {
                controller.close();
            }
        })
    };
    // With no date, the picker opens on today.
    let now = today.try_get().unwrap_or_else(utc_today);
    let initial = date.try_get().flatten().unwrap_or(now);
    // The field's date, today and the rules, read together: one declared
    // input.
    let read = move || {
        (
            date.try_get().flatten(),
            today.try_get().unwrap_or_else(utc_today),
            revision.try_get().unwrap_or(0),
        )
    };
    match style {
        PickerStyle::Classic => {
            let pick = pick.clone();
            let picker = Md3DatePicker::new(initial.year, initial.month)
                .with_locale(calendar.borrow().clone())
                .with_today(now)
                .with_on_date_selected(move |d| pick(d, true));
            let picker_rules = rules.clone();
            // Only a new date from the field goes to the calendar: reapplying every time
            // would undo the user's month and year navigation. The date is a
            // declared input (applied once per change) and the calendar follows the
            // language of the layout context. With no date, the calendar shows
            // today's month and marks no choice.
            Box::new(
                StateObserver::new(picker, |_| {})
                    .with_layout_context(move |p: &mut Md3DatePicker, _| {
                        p.set_locale(calendar.borrow().clone());
                    })
                    .with_layout_input(read, move |p: &mut Md3DatePicker, (current, now, _)| {
                        // The rules first: the date is then kept inside them.
                        picker_rules.borrow().give_to_picker(p);
                        p.set_today(Some(now));
                        p.set_selected_date(current);
                        p.set_focused_date(current.unwrap_or(now));
                    }),
            )
        }
        PickerStyle::Wheel => {
            let pick = pick.clone();
            let wheel = Md3DateWheel::new(initial)
                .with_locale(calendar.borrow().clone())
                .with_on_change(move |d| pick(d, false));
            let wheel_rules = rules.clone();
            // Declared inputs, as in the calendar above.
            Box::new(
                StateObserver::new(wheel, |_| {})
                    .with_layout_context(move |w: &mut Md3DateWheel, _| {
                        w.set_locale(calendar.borrow().clone());
                    })
                    .with_layout_input(read, move |w: &mut Md3DateWheel, (current, now, _)| {
                        let rules = wheel_rules.borrow();
                        w.set_date_limits(rules.rules.limits.clone());
                        let (min, max) = rules.rules.year_range;
                        w.set_year_range(min, max);
                        w.set_calendar(rules.rules.calendar);
                        let d = current.unwrap_or(now);
                        if w.date() != d {
                            w.set_date(d);
                        }
                    }),
            )
        }
    }
}

#[cfg_attr(feature = "inspector", track_caller)]
fn date_popover(
    field: Md3TextField,
    content: Box<dyn Widget>,
    controller: PopoverController,
) -> Md3Popover<Md3TextField> {
    // The field's own controller: the open state is carried across a
    // rebuild of the field.
    Md3Popover::from_boxed(field, content)
        .with_trigger(PopoverTrigger::Manual)
        .with_own_controller(controller)
        .with_arrow(false)
}

impl Widget for Md3DateField {
    delegate_popover!();

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        if ctx.locale != self.locale {
            self.locale = ctx.locale;
            let mut calendar = CalendarLocale::for_locale(ctx.locale);
            calendar.set_calendar(self.rules.borrow().rules.calendar);
            *self.calendar.borrow_mut() = calendar;
            self.refresh_text();
        }
        // The error shows the expected format, such as "dd/mm/yyyy", or
        // why the date is not allowed.
        let error = self.invalid.try_get().flatten().map(|issue| {
            issue.message(
                || date_hint(&self.calendar.borrow(), ctx.strings()),
                ctx.strings(),
            )
        });
        let label = self.calendar.borrow().picker_label.clone();
        let field = self.popover.anchor_mut();
        if field.owner_error() != error.as_deref() {
            field.set_validation_error(error);
        }
        set_icon_label(field, Md3IconPaths::CALENDAR_TODAY, label);
        self.marks.layout(&mut self.popover, engine, ctx)
    }
}

/// Accessible name of the icon in the current language.
fn set_icon_label(field: &mut Md3TextField, icon: &'static str, label: String) {
    let current = match &field.trailing_action() {
        Some(TrailingAction::Icon { label, .. }) => Some(label.as_str()),
        _ => None,
    };
    if current != Some(label.as_str()) {
        field.set_trailing_action(Some(TrailingAction::Icon { icon, label }));
    }
}

/// Expected format in the language, for the error message: the calendar's
/// order and separator with the letters of `strings` (`dd/mm/aaaa`,
/// `mm/dd/yyyy`, `TT.MM.JJJJ`).
fn date_hint(calendar: &CalendarLocale, strings: &UiStrings) -> String {
    let s = calendar.date_separator;
    let (d, m, y) = (
        strings.date_hint_day,
        strings.date_hint_month,
        strings.date_hint_year,
    );
    match calendar.date_order {
        DateOrder::DayMonthYear => format!("{d}{s}{m}{s}{y}"),
        DateOrder::MonthDayYear => format!("{m}{s}{d}{s}{y}"),
        DateOrder::YearMonthDay => format!("{y}{s}{m}{s}{d}"),
    }
}

/// The language uses a 12-hour clock (AM/PM).
fn uses_12h(locale: Locale) -> bool {
    locale.hour_cycle() == HourCycle::H12
}

/// Time in the language's short format ([`Locale::format_time`], CLDR):
/// `15:05`, `3:05 PM`, or `9:05` in es-ES and ja-JP.
fn format_time(locale: Locale, hours_24: u32, minutes: u32) -> String {
    let clamp = |v: u32, max: u8| u8::try_from(v).map_or(max, |v| v.min(max));
    locale.format_time(clamp(hours_24, 23), clamp(minutes, 59))
}

/// Reads `15:05`, `9:5`, `3:05 PM` or `3:05pm`; `None` when it is not a time.
fn parse_time(text: &str) -> Option<(u32, u32)> {
    let lower = text.trim().to_ascii_lowercase();
    let (clock, period) = if let Some(rest) = lower.strip_suffix("pm") {
        (rest.trim(), Some(true))
    } else if let Some(rest) = lower.strip_suffix("am") {
        (rest.trim(), Some(false))
    } else {
        (lower.as_str(), None)
    };
    let (h, m) = clock.split_once([':', 'h', '.'])?;
    let h: u32 = h.trim().parse().ok()?;
    let m: u32 = if m.trim().is_empty() {
        0
    } else {
        m.trim().parse().ok()?
    };
    if m > 59 {
        return None;
    }
    let h = match period {
        Some(pm) if (1..=12).contains(&h) => h % 12 + if pm { 12 } else { 0 },
        Some(_) => return None,
        None if h < 24 => h,
        None => return None,
    };
    Some((h, m))
}

/// Time field with a clock icon that opens the picker in a popover.
///
/// ```
/// use iron_components::widgets::date_field::{Md3TimeField, PickerStyle};
///
/// let field = Md3TimeField::new("Reminder")
///     .with_time(15, 5)
///     .with_style(PickerStyle::Wheel);
/// assert_eq!(field.text(), "3:05 PM");
/// ```
pub struct Md3TimeField {
    popover: Md3Popover<Md3TextField>,
    controller: PopoverController,
    text: Signal<String>,
    time: Signal<Option<(u32, u32)>>,
    invalid: Signal<Option<FieldIssue>>,
    locale: Rc<RefCell<Locale>>,
    /// Earliest and latest times and the minute step, shared with the
    /// picker.
    limits: SharedTimeLimits,
    /// Changes when the limits do: the picker reads it to apply them again.
    revision: Signal<u64>,
    style: PickerStyle,
    on_change: TimeCallback,
    on_clear: ClearCallback,
    marks: FieldRetained,
}

impl std::fmt::Debug for Md3TimeField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3TimeField")
            .field("time", &self.time.try_get())
            .field("style", &self.style)
            .finish_non_exhaustive()
    }
}

impl Md3TimeField {
    iron_controls::text_input_builders!(
        delegate |this| this.popover.anchor(), mut this.popover.anchor_mut()
    );
    iron_controls::interaction_event_builders!(
        delegate |this| this.popover.anchor(), mut this.popover.anchor_mut()
    );
    iron_controls::field_status_builders!(
        delegate |this| this.popover.anchor(), mut this.popover.anchor_mut(),
        // The typed text that is not a value of this field counts at once.
        invalid this.popover.anchor().is_invalid() || this.invalid.try_get().flatten().is_some(),
        then mark_status
    );
    // The app's validators read the field's text. The field's own errors
    // (a text the format does not read, a value the limits do not allow)
    // win over theirs, as a text field's built-in rules do.
    iron_controls::field_status_builders!(
        validators delegate |this| this.popover.anchor(), mut this.popover.anchor_mut(),
        then mark_status
    );
    iron_controls::autofocus!(builders delegate |this| this.popover.anchor(), mut this.popover.anchor_mut());

    /// The field's layout is recorded by this widget: a status change lays
    /// both out again.
    fn mark_status(&mut self) {
        self.marks
            .mark(iron_controls::widget_kit::field_status::STATUS_DIRTY);
    }

    time_limits_builders!();

    /// Changes the limits shared with the picker and lays the picker out
    /// with them again. The field's time is not moved: a typed time
    /// outside the limits is rejected with the reason.
    fn update_time_limits(&mut self, change: impl FnOnce(&mut TimeLimits)) {
        change(&mut self.limits.borrow_mut());
        self.revision
            .set(self.revision.try_get().unwrap_or(0).wrapping_add(1));
        self.marks.mark(Dirty::ALL);
    }

    fn read_time_limits(&self) -> TimeLimits {
        *self.limits.borrow()
    }

    /// Fixed id (for example `WidgetId::from_key`) of the field: an app
    /// that rebuilds it keeps the focus and the open picker.
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.popover.anchor_mut().id = id;
        self
    }

    /// Empty field with the label `label` and the classic picker (clock face).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>) -> Self {
        let text = Signal::new(String::new());
        let time = Signal::new(None);
        let invalid = Signal::new(None);
        let locale = Rc::new(RefCell::new(Locale::default()));
        let limits: SharedTimeLimits = Rc::default();
        let revision = Signal::new(0_u64);
        let on_change: TimeCallback = Rc::default();
        let on_clear: ClearCallback = Rc::default();
        let controller = PopoverController::new();
        let field = time_text_field(
            label.into(),
            text,
            time,
            invalid,
            (locale.clone(), limits.clone()),
            (on_change.clone(), on_clear.clone()),
            controller.clone(),
        );
        let content = time_content(
            PickerStyle::Classic,
            text,
            time,
            invalid,
            (locale.clone(), limits.clone(), revision),
            on_change.clone(),
        );
        let mut marks = FieldRetained::new();
        marks.watch(text);
        marks.watch(invalid);
        marks.watch(time);
        Self {
            popover: date_popover(field, content, controller.clone()),
            controller,
            text,
            time,
            invalid,
            locale,
            limits,
            revision,
            style: PickerStyle::Classic,
            on_change,
            on_clear,
            marks,
        }
    }

    /// Chooses the popover picker: clock face (default) or wheel.
    pub fn with_style(mut self, style: PickerStyle) -> Self {
        if style != self.style {
            self.style = style;
            let content = time_content(
                style,
                self.text,
                self.time,
                self.invalid,
                (self.locale.clone(), self.limits.clone(), self.revision),
                self.on_change.clone(),
            );
            let field = std::mem::replace(self.popover.anchor_mut(), Md3TextField::new(""));
            self.popover = date_popover(field, content, self.controller.clone());
            self.marks.mark(Dirty::ALL);
        }
        self
    }

    /// Initial time, hours from 0 to 23, and minutes.
    pub fn with_time(mut self, hours_24: u32, minutes: u32) -> Self {
        self.set_time(Some((hours_24, minutes)));
        self
    }

    /// Called with `(hours from 0 to 23, minutes)` when the user chooses a
    /// time or types a whole one (two minute digits, and AM/PM on a
    /// 12-hour clock; on Enter or blur, any time it reads) that the time
    /// limits allow.
    pub fn with_on_change(self, callback: impl Fn(u32, u32) + 'static) -> Self {
        *self.on_change.borrow_mut() = Some(Rc::new(callback));
        self
    }

    /// Called when the user empties a field that had a time.
    pub fn with_on_clear(self, callback: impl Fn() + 'static) -> Self {
        *self.on_clear.borrow_mut() = Some(Rc::new(callback));
        self
    }

    /// Enter, blur or a value set by assistive technology takes any
    /// time the field reads.
    fn commit_typed(&mut self) {
        let typed = read_time(
            *self.locale.borrow(),
            &self.limits.borrow(),
            &self.text(),
            true,
        );
        let callbacks = (self.on_change.clone(), self.on_clear.clone());
        apply_typed(typed, self.time, self.invalid, |v| {
            report_time(&callbacks, v)
        });
    }

    /// Current time `(0 to 23, minutes)`, if any.
    pub fn time(&self) -> Option<(u32, u32)> {
        self.time.try_get().flatten()
    }

    /// Text of the field.
    pub fn text(&self) -> String {
        self.text.try_get().unwrap_or_default()
    }

    /// Changes the time programmatically (without calling the callback).
    pub fn set_time(&mut self, time: Option<(u32, u32)>) {
        let time = time.map(|(h, m)| (h % 24, m.min(59)));
        let locale = *self.locale.borrow();
        self.time.set(time);
        self.invalid.set(None);
        self.text
            .set(time.map_or_else(String::new, |(h, m)| format_time(locale, h, m)));
    }

    /// Opens the picker (like the icon).
    pub fn open_picker(&self) {
        self.marks.mark(Dirty::PAINT | Dirty::TEXT);
        self.controller.open();
    }

    /// The picker is open.
    pub fn is_picker_open(&self) -> bool {
        self.controller.is_open()
    }

    /// Inner text field.
    pub fn field(&self) -> &Md3TextField {
        self.popover.anchor()
    }

    /// Explicit changes over the theme's slot of the inner text field
    /// (`TextField` or `TextFieldFilled`), its interaction states included.
    pub fn field_style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        self.popover.anchor().style()
    }

    /// Per-instance style of the inner text field: what it sets replaces the
    /// theme's value for this field only.
    #[must_use]
    pub fn with_field_style(
        mut self,
        style: iron_controls::widget_kit::style::StyleOverride,
    ) -> Self {
        self.set_field_style(style);
        self
    }

    /// Changes the per-instance style of the inner text field and repaints,
    /// only if it changed.
    pub fn set_field_style(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
        if *self.field_style() != style {
            self.popover.anchor_mut().set_style(style);
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }
}

#[cfg_attr(feature = "inspector", track_caller)]
fn time_text_field(
    label: String,
    text: Signal<String>,
    time: Signal<Option<(u32, u32)>>,
    invalid: Signal<Option<FieldIssue>>,
    (locale, limits): (Rc<RefCell<Locale>>, SharedTimeLimits),
    callbacks: (TimeCallback, ClearCallback),
    controller: PopoverController,
) -> Md3TextField {
    Md3TextField::new(label)
        .with_value(text)
        .with_trailing_icon(Md3IconPaths::ACCESS_TIME, "", move || controller.toggle())
        .with_on_change(move |typed| {
            let typed = read_time(*locale.borrow(), &limits.borrow(), typed, false);
            apply_typed(typed, time, invalid, |v| report_time(&callbacks, v));
        })
}

/// Reports a typed time, or its clear.
fn report_time(callbacks: &(TimeCallback, ClearCallback), value: Option<(u32, u32)>) {
    match value {
        Some((h, m)) => {
            let callback = callbacks.0.borrow().clone();
            if let Some(cb) = callback {
                cb(h, m);
            }
        }
        None => report_clear(&callbacks.1),
    }
}

/// Popover content: clock face or wheel, following the field's time and
/// limits.
#[cfg_attr(feature = "inspector", track_caller)]
fn time_content(
    style: PickerStyle,
    text: Signal<String>,
    time: Signal<Option<(u32, u32)>>,
    invalid: Signal<Option<FieldIssue>>,
    (locale, limits, revision): (Rc<RefCell<Locale>>, SharedTimeLimits, Signal<u64>),
    on_change: TimeCallback,
) -> Box<dyn Widget> {
    // The field's time and the revision of its limits, read together: one
    // declared input.
    let read = move || (time.try_get().flatten(), revision.try_get().unwrap_or(0));
    let pick = {
        let locale = locale.clone();
        Rc::new(move |h: u32, m: u32| {
            time.set(Some((h, m)));
            invalid.set(None);
            text.set(format_time(*locale.borrow(), h, m));
            let callback = on_change.borrow().clone();
            if let Some(cb) = callback {
                cb(h, m);
            }
        })
    };
    let (h0, m0) = time.try_get().flatten().unwrap_or((12, 0));
    let h12 = uses_12h(*locale.borrow());
    match style {
        PickerStyle::Classic => {
            let pick = pick.clone();
            let mut picker = Md3TimePicker::new(1, m0, false)
                .with_24h(!h12)
                .with_on_time_selected(move |h, m, pm| pick(h % 12 + if pm { 12 } else { 0 }, m));
            picker.set_hours_24(h0);
            // The time is a declared input (applied once per change).
            // The 12 or 24 hour clock follows the language of the layout context.
            Box::new(
                StateObserver::new(picker, |_| {})
                    .with_layout_context(|p: &mut Md3TimePicker, ctx| {
                        p.set_24h(!uses_12h(ctx.locale));
                    })
                    .with_layout_input(read, move |p: &mut Md3TimePicker, (current, _)| {
                        // The limits first: the time is then kept inside them.
                        p.set_time_limits(*limits.borrow());
                        if let Some((h, m)) = current {
                            if p.hours_24() != h {
                                p.set_hours_24(h);
                            }
                            if p.minutes != m {
                                p.set_minutes(m);
                            }
                        }
                    }),
            )
        }
        PickerStyle::Wheel => {
            let pick = pick.clone();
            let wheel = Md3TimeWheel::new(h0, m0)
                .with_24h(!h12)
                .with_on_change(move |h, m| pick(h, m));
            Box::new(
                StateObserver::new(wheel, |_| {})
                    .with_layout_context(|w: &mut Md3TimeWheel, ctx| {
                        w.set_24h(!uses_12h(ctx.locale));
                    })
                    .with_layout_input(read, move |w: &mut Md3TimeWheel, (current, _)| {
                        w.set_time_limits(*limits.borrow());
                        if let Some((h, m)) = current {
                            if (w.hours_24(), w.minutes()) != (h, m) {
                                w.set_time(h, m);
                            }
                        }
                    }),
            )
        }
    }
}

impl Widget for Md3TimeField {
    delegate_popover!();

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        if ctx.locale != *self.locale.borrow() {
            *self.locale.borrow_mut() = ctx.locale;
            if let Some((h, m)) = self.time.try_get().flatten() {
                self.text.set(format_time(ctx.locale, h, m));
            }
        }
        // The error shows the expected format, or why the time is not
        // allowed.
        let hint = iron_engine_core::locale::TimeFormat::short(ctx.locale).input_hint();
        let error = self
            .invalid
            .try_get()
            .flatten()
            .map(|issue| issue.message(|| hint.to_string(), ctx.strings()));
        let field = self.popover.anchor_mut();
        if field.owner_error() != error.as_deref() {
            field.set_validation_error(error);
        }
        set_icon_label(
            field,
            Md3IconPaths::ACCESS_TIME,
            ctx.strings().time_label.to_string(),
        );
        self.marks.layout(&mut self.popover, engine, ctx)
    }
}

type RangeCallback = Rc<RefCell<Option<Rc<dyn Fn(CalendarDate, CalendarDate)>>>>;

/// Separator between the two dates of the range in the field.
const RANGE_SEPARATOR: &str = " – ";

/// Range in the language's format, such as `01/10/2026 – 15/10/2026`.
fn format_range(calendar: &CalendarLocale, start: CalendarDate, end: CalendarDate) -> String {
    format!(
        "{}{RANGE_SEPARATOR}{}",
        short_date(calendar, start),
        short_date(calendar, end)
    )
}

/// The start and end texts of a typed range.
fn split_range(text: &str) -> Option<(&str, &str)> {
    ["–", " - ", " a ", " to "]
        .iter()
        .find_map(|sep| text.split_once(sep))
}

/// Reads `start – end` (accepts `–`, `-` surrounded by spaces or ` a `); the end
/// cannot come before the start.
fn parse_range(calendar: &CalendarLocale, text: &str) -> Option<(CalendarDate, CalendarDate)> {
    let format = DateFormat::short(calendar);
    let (a, b) = split_range(text)?;
    let (start, end) = (format.parse(a.trim())?, format.parse(b.trim())?);
    let key = |d: CalendarDate| (d.year, d.month, d.day);
    (key(end) >= key(start)).then_some((start, end))
}

/// Range field with a calendar icon that opens the range picker
/// in a popover. Once start and end are chosen, the field shows `start – end` in the
/// language's format and the popover closes; the typed text is read back.
///
/// ```
/// use iron_components::widgets::date_field::Md3DateRangeField;
/// use md3_design::motion::CalendarDate;
///
/// let field = Md3DateRangeField::new("Trip")
///     .with_range(CalendarDate::new(2026, 10, 1), CalendarDate::new(2026, 10, 15));
/// assert_eq!(field.text(), "10/01/2026 – 10/15/2026");
/// ```
pub struct Md3DateRangeField {
    popover: Md3Popover<Md3TextField>,
    controller: PopoverController,
    text: Signal<String>,
    range: Signal<Option<(CalendarDate, CalendarDate)>>,
    today: Signal<CalendarDate>,
    invalid: Signal<Option<FieldIssue>>,
    calendar: Rc<RefCell<CalendarLocale>>,
    /// Calendar system, limits, year range, first day of the week and
    /// unavailable days in a range, shared with the picker.
    rules: SharedRules,
    /// Changes when the rules do: the picker reads it to apply them again.
    revision: Signal<u64>,
    locale: Locale,
    on_change: RangeCallback,
    on_clear: ClearCallback,
    marks: FieldRetained,
}

/// Reports a typed range, or its clear.
fn report_range(
    callbacks: &(RangeCallback, ClearCallback),
    value: Option<(CalendarDate, CalendarDate)>,
) {
    match value {
        Some((a, b)) => {
            let callback = callbacks.0.borrow().clone();
            if let Some(cb) = callback {
                cb(a, b);
            }
        }
        None => report_clear(&callbacks.1),
    }
}

impl std::fmt::Debug for Md3DateRangeField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3DateRangeField")
            .field("range", &self.range.try_get())
            .finish_non_exhaustive()
    }
}

impl Md3DateRangeField {
    iron_controls::text_input_builders!(
        delegate |this| this.popover.anchor(), mut this.popover.anchor_mut()
    );
    iron_controls::interaction_event_builders!(
        delegate |this| this.popover.anchor(), mut this.popover.anchor_mut()
    );
    iron_controls::field_status_builders!(
        delegate |this| this.popover.anchor(), mut this.popover.anchor_mut(),
        // The typed text that is not a value of this field counts at once.
        invalid this.popover.anchor().is_invalid() || this.invalid.try_get().flatten().is_some(),
        then mark_status
    );
    // The app's validators read the field's text. The field's own errors
    // (a text the format does not read, a value the limits do not allow)
    // win over theirs, as a text field's built-in rules do.
    iron_controls::field_status_builders!(
        validators delegate |this| this.popover.anchor(), mut this.popover.anchor_mut(),
        then mark_status
    );
    iron_controls::autofocus!(builders delegate |this| this.popover.anchor(), mut this.popover.anchor_mut());

    /// The field's layout is recorded by this widget: a status change lays
    /// both out again.
    fn mark_status(&mut self) {
        self.marks
            .mark(iron_controls::widget_kit::field_status::STATUS_DIRTY);
    }

    date_limits_builders!();

    fn update_date_limits(&mut self, change: impl FnOnce(&mut DateLimits)) {
        self.update_rules(|r| change(&mut r.rules.limits));
    }

    fn read_date_limits(&self) -> DateLimits {
        self.rules.borrow().rules.limits.clone()
    }

    /// Changes the rules shared with the picker and lays the picker out
    /// with them again.
    fn update_rules(&mut self, change: impl FnOnce(&mut FieldRules)) {
        change(&mut self.rules.borrow_mut());
        self.revision
            .set(self.revision.try_get().unwrap_or(0).wrapping_add(1));
        self.marks.mark(Dirty::ALL);
    }

    calendar_view_builders!();

    /// Applies one calendar setting to the field and passes it to its
    /// picker. The text of the field follows the calendar system.
    fn change_calendar_view(&mut self, change: CalendarViewChange) {
        self.update_rules(|r| r.apply(change));
        if let CalendarViewChange::Calendar(calendar) = change {
            self.calendar.borrow_mut().set_calendar(calendar);
            self.refresh_text();
        }
    }

    fn read_calendar_view(&self) -> CalendarView {
        self.rules.borrow().view(&self.calendar.borrow())
    }

    /// A range may span unavailable days (only its ends must be
    /// available). Off by default: such a range is not taken, typed or
    /// picked.
    #[must_use]
    pub fn with_allow_unavailable_in_range(mut self, allow: bool) -> Self {
        self.set_allow_unavailable_in_range(allow);
        self
    }

    /// See [`with_allow_unavailable_in_range`](Self::with_allow_unavailable_in_range).
    pub fn set_allow_unavailable_in_range(&mut self, allow: bool) {
        self.update_rules(|r| r.allow_unavailable_in_range = allow);
    }

    /// A range may span unavailable days.
    pub fn allows_unavailable_in_range(&self) -> bool {
        self.rules.borrow().allow_unavailable_in_range
    }

    /// Writes the range again in the field's format.
    fn refresh_text(&mut self) {
        if let Some((a, b)) = self.range.try_get().flatten() {
            self.text.set(format_range(&self.calendar.borrow(), a, b));
        }
    }

    /// Fixed id (for example `WidgetId::from_key`) of the field: an app
    /// that rebuilds it keeps the focus and the open picker.
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.popover.anchor_mut().id = id;
        self
    }

    /// Empty field with the label `label`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>) -> Self {
        let text = Signal::new(String::new());
        let range = Signal::new(None);
        let today = Signal::new(utc_today());
        let invalid = Signal::new(None);
        let calendar = Rc::new(RefCell::new(CalendarLocale::for_locale(Locale::default())));
        let rules: SharedRules = Rc::default();
        let revision = Signal::new(0_u64);
        let on_change: RangeCallback = Rc::default();
        let on_clear: ClearCallback = Rc::default();
        let controller = PopoverController::new();
        let field = {
            let calendar = calendar.clone();
            let rules = rules.clone();
            let callbacks = (on_change.clone(), on_clear.clone());
            let controller = controller.clone();
            let open_label = calendar.borrow().picker_label.clone();
            Md3TextField::new(label.into())
                .with_value(text)
                .with_trailing_icon(Md3IconPaths::CALENDAR_TODAY, open_label, move || {
                    controller.toggle()
                })
                .with_on_change(move |typed| {
                    let typed = read_range(&calendar.borrow(), &rules.borrow(), typed, false);
                    apply_typed(typed, range, invalid, |v| report_range(&callbacks, v));
                })
        };
        let content = {
            let (calendar, on_change, controller) =
                (calendar.clone(), on_change.clone(), controller.clone());
            let pick_calendar = calendar.clone();
            // The picker opens on today's month and marks today.
            let now = today.try_get().unwrap_or_else(utc_today);
            let picker = Md3DateRangePicker::new(now.year, now.month)
                .with_locale(calendar.borrow().clone())
                .with_today(now)
                .with_on_range_change(move |start, end| {
                    // Only the complete pair goes to the field; the popover then closes.
                    if let Some(end) = end {
                        range.set(Some((start, end)));
                        invalid.set(None);
                        text.set(format_range(&pick_calendar.borrow(), start, end));
                        let callback = on_change.borrow().clone();
                        if let Some(cb) = callback {
                            cb(start, end);
                        }
                        controller.close();
                    }
                });
            // Only a new range from the field (typed or set by
            // program) goes to the picker: reapplying every time would erase the start already chosen.
            // The range is a declared input, applied once per change.
            // The picker follows the language of the layout context, like the
            // calendar of the date field.
            let context_calendar = calendar.clone();
            let picker_rules = rules.clone();
            StateObserver::new(picker, |_| {})
                .with_layout_context(move |p: &mut Md3DateRangePicker, _| {
                    p.set_locale(context_calendar.borrow().clone());
                })
                .with_layout_input(
                    move || {
                        (
                            range.try_get().flatten(),
                            today.try_get().unwrap_or_else(utc_today),
                            revision.try_get().unwrap_or(0),
                        )
                    },
                    move |p: &mut Md3DateRangePicker, (current, now, _)| {
                        // The rules first: the range is then shown inside them.
                        let rules = picker_rules.borrow();
                        p.set_date_limits(rules.rules.limits.clone());
                        let (min, max) = rules.rules.year_range;
                        p.set_year_range(min, max);
                        p.set_calendar(rules.rules.calendar);
                        p.set_allow_unavailable_in_range(rules.allow_unavailable_in_range);
                        if let Some(first) = rules.first_weekday {
                            p.set_first_weekday(first);
                        }
                        p.set_today(Some(now));
                        match current {
                            Some((a, b)) => p.set_range(Some(a), Some(b)),
                            None if p.start().is_none() => p.show_date(now),
                            None => {}
                        }
                    },
                )
        };
        // The range picker takes the width of the parent: in the popover, that of a
        // calendar (360 dp, like the date picker).
        let mut sized = FlexContainer::col();
        sized.style.width = CssValue::Dp(360.0);
        sized.add_child(content);
        let mut marks = FieldRetained::new();
        marks.watch(text);
        marks.watch(invalid);
        marks.watch(range);
        Self {
            popover: date_popover(field, Box::new(sized), controller.clone()),
            controller,
            text,
            range,
            today,
            invalid,
            calendar,
            rules,
            revision,
            locale: Locale::default(),
            on_change,
            on_clear,
            marks,
        }
    }

    /// Initial range.
    pub fn with_range(mut self, start: CalendarDate, end: CalendarDate) -> Self {
        self.set_range(Some((start, end)));
        self
    }

    /// Today's date in the app's time zone. With no range, the
    /// picker opens on its month, and it is marked. Default: the UTC date of
    /// the system clock (the core has no local time zone).
    pub fn with_today(self, today: CalendarDate) -> Self {
        self.set_today(today);
        self
    }

    /// Changes today's date (see [with_today](Self::with_today)).
    pub fn set_today(&self, today: CalendarDate) {
        self.today.set(today);
    }

    /// Called with `(start, end)` when the user chooses a range or types a
    /// whole one (once the end date is whole; on Enter or blur, any
    /// range the format reads).
    pub fn with_on_change(self, callback: impl Fn(CalendarDate, CalendarDate) + 'static) -> Self {
        *self.on_change.borrow_mut() = Some(Rc::new(callback));
        self
    }

    /// Called when the user empties a field that had a range.
    pub fn with_on_clear(self, callback: impl Fn() + 'static) -> Self {
        *self.on_clear.borrow_mut() = Some(Rc::new(callback));
        self
    }

    /// Enter, blur or a value set by assistive technology takes any
    /// range the format reads.
    fn commit_typed(&mut self) {
        let typed = read_range(
            &self.calendar.borrow(),
            &self.rules.borrow(),
            &self.text(),
            true,
        );
        let callbacks = (self.on_change.clone(), self.on_clear.clone());
        apply_typed(typed, self.range, self.invalid, |v| {
            report_range(&callbacks, v)
        });
    }

    /// Current range `(start, end)`, if any.
    pub fn range(&self) -> Option<(CalendarDate, CalendarDate)> {
        self.range.try_get().flatten()
    }

    /// Text of the field.
    pub fn text(&self) -> String {
        self.text.try_get().unwrap_or_default()
    }

    /// Changes the range programmatically (without calling the callback).
    pub fn set_range(&mut self, range: Option<(CalendarDate, CalendarDate)>) {
        let text = range.map_or_else(String::new, |(a, b)| {
            format_range(&self.calendar.borrow(), a, b)
        });
        self.range.set(range);
        self.invalid.set(None);
        self.text.set(text);
    }

    /// Opens the picker (like the icon).
    pub fn open_picker(&self) {
        self.marks.mark(Dirty::PAINT | Dirty::TEXT);
        self.controller.open();
    }

    /// The picker is open.
    pub fn is_picker_open(&self) -> bool {
        self.controller.is_open()
    }

    /// Inner text field.
    pub fn field(&self) -> &Md3TextField {
        self.popover.anchor()
    }

    /// Explicit changes over the theme's slot of the inner text field
    /// (`TextField` or `TextFieldFilled`), its interaction states included.
    pub fn field_style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        self.popover.anchor().style()
    }

    /// Per-instance style of the inner text field: what it sets replaces the
    /// theme's value for this field only.
    #[must_use]
    pub fn with_field_style(
        mut self,
        style: iron_controls::widget_kit::style::StyleOverride,
    ) -> Self {
        self.set_field_style(style);
        self
    }

    /// Changes the per-instance style of the inner text field and repaints,
    /// only if it changed.
    pub fn set_field_style(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
        if *self.field_style() != style {
            self.popover.anchor_mut().set_style(style);
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }
}

impl Widget for Md3DateRangeField {
    delegate_popover!();

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        if ctx.locale != self.locale {
            self.locale = ctx.locale;
            let mut calendar = CalendarLocale::for_locale(ctx.locale);
            calendar.set_calendar(self.rules.borrow().rules.calendar);
            *self.calendar.borrow_mut() = calendar;
            self.refresh_text();
        }
        let error = self.invalid.try_get().flatten().map(|issue| {
            issue.message(
                || {
                    let hint = date_hint(&self.calendar.borrow(), ctx.strings());
                    format!("{hint}{RANGE_SEPARATOR}{hint}")
                },
                ctx.strings(),
            )
        });
        let label = self.calendar.borrow().picker_label.clone();
        let field = self.popover.anchor_mut();
        if field.owner_error() != error.as_deref() {
            field.set_validation_error(error);
        }
        set_icon_label(field, Md3IconPaths::CALENDAR_TODAY, label);
        self.marks.layout(&mut self.popover, engine, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> LayoutRect {
        LayoutRect::new(0.0, 0.0, 320.0, 56.0)
    }

    fn alt_down() -> DomEvent {
        DomEvent::new(DomEventKind::KeyDown {
            key_code: 40,
            shift: false,
            ctrl: false,
            alt: true,
        })
    }

    /// Back (the commit of the gesture and Escape) and the gesture
    /// in progress reach the popover of the date, time and range fields, and
    /// Alt+Down opens it, as in the color field.
    #[test]
    fn back_escape_and_alt_down_reach_the_picker_of_every_field() {
        fn check(mut field: Box<dyn Widget>, open: &dyn Fn(&dyn Widget) -> bool, name: &str) {
            let id = field.id();
            // Opened by the icon (the same controller as Alt+Down).
            if let Some(trailing) = field
                .as_any()
                .downcast_ref::<Md3DateField>()
                .map(|f| f.field().trailing_action_id())
                .or_else(|| {
                    field
                        .as_any()
                        .downcast_ref::<Md3TimeField>()
                        .map(|f| f.field().trailing_action_id())
                })
                .or_else(|| {
                    field
                        .as_any()
                        .downcast_ref::<Md3DateRangeField>()
                        .map(|f| f.field().trailing_action_id())
                })
            {
                field.dispatch_event_to_target(
                    id,
                    &DomEvent::new(DomEventKind::AccessibilityItem {
                        target: trailing,
                        activate: true,
                    }),
                    rect(),
                );
            }
            assert!(open(field.as_ref()), "{name}: the icon opens the picker");
            assert!(
                field.predictive_back(Some(0.5)),
                "{name}: the back gesture belongs to the open popover"
            );
            assert!(
                open(field.as_ref()),
                "{name}: the gesture does not close it yet"
            );
            assert!(
                field.dismiss_active_modal(),
                "{name}: Back closes the picker"
            );
            assert!(!open(field.as_ref()), "{name}: closed after Back");
            field.dispatch_event_to_target(id, &alt_down(), rect());
            assert!(open(field.as_ref()), "{name}: Alt+Down opens the picker");
            assert!(field.dismiss_active_modal());
            assert!(!open(field.as_ref()));
            assert!(
                !field.dismiss_active_modal(),
                "{name}: without a popover, Back moves on"
            );
            assert!(!field.predictive_back(Some(0.5)));
        }
        check(
            Box::new(Md3DateField::new("Date")),
            &|w| {
                w.as_any()
                    .downcast_ref::<Md3DateField>()
                    .is_some_and(Md3DateField::is_picker_open)
            },
            "date",
        );
        check(
            Box::new(Md3DateField::new("Date").with_style(PickerStyle::Wheel)),
            &|w| {
                w.as_any()
                    .downcast_ref::<Md3DateField>()
                    .is_some_and(Md3DateField::is_picker_open)
            },
            "date (wheel)",
        );
        check(
            Box::new(Md3TimeField::new("Time")),
            &|w| {
                w.as_any()
                    .downcast_ref::<Md3TimeField>()
                    .is_some_and(Md3TimeField::is_picker_open)
            },
            "time",
        );
        check(
            Box::new(Md3DateRangeField::new("Period")),
            &|w| {
                w.as_any()
                    .downcast_ref::<Md3DateRangeField>()
                    .is_some_and(Md3DateRangeField::is_picker_open)
            },
            "period",
        );
    }

    /// Lays the field out once in `locale` (the pickers' declared inputs and
    /// the context are applied before a layout).
    fn lay_out(field: &mut dyn Widget, locale: Locale) {
        let mut engine = LayoutEngine::new();
        let ctx = CssContext::new(480.0, 800.0).with_locale(locale);
        let _ = field.layout(&mut engine, &ctx);
    }

    /// The picker `T` inside the open popover of `field`.
    fn picker<T: Widget + 'static>(field: &dyn Widget) -> Option<&T> {
        fn walk<T: Widget + 'static>(w: &dyn Widget) -> Option<&T> {
            if let Some(observer) = w.as_any().downcast_ref::<StateObserver<T>>() {
                return Some(observer.inner());
            }
            w.semantic_children().into_iter().find_map(walk::<T>)
        }
        walk(field)
    }

    /// With no date, the pickers open on today, and the calendars
    /// mark it.
    #[test]
    fn pickers_open_on_today_by_default() {
        let today = crate::pickers_family::pickers::utc_today();
        let mut date = Md3DateField::new("Date");
        date.open_picker();
        lay_out(&mut date, Locale::PtBr);
        let calendar = picker::<Md3DatePicker>(&date).map(|p| (p.year, p.month, p.today));
        assert_eq!(calendar, Some((today.year, today.month, Some(today))));

        let mut wheel = Md3DateField::new("Date").with_style(PickerStyle::Wheel);
        wheel.open_picker();
        lay_out(&mut wheel, Locale::PtBr);
        assert_eq!(
            picker::<Md3DateWheel>(&wheel).map(Md3DateWheel::date),
            Some(today)
        );
        assert_eq!(Md3DateWheel::default().date(), today);

        let mut range = Md3DateRangeField::new("Period");
        range.open_picker();
        lay_out(&mut range, Locale::PtBr);
        let shown = picker::<Md3DateRangePicker>(&range).map(Md3DateRangePicker::displayed_month);
        assert_eq!(shown, Some((today.year, today.month)));
    }

    /// The clock of the time field follows the locale of the layout
    /// context (12 h in en-US, 24 h in pt-BR), not the one at build time.
    #[test]
    fn time_picker_clock_follows_the_context_locale() {
        let mut dial = Md3TimeField::new("Time").with_time(15, 5);
        dial.open_picker();
        lay_out(&mut dial, Locale::EnUs);
        let clock =
            |f: &Md3TimeField| picker::<Md3TimePicker>(f).map(|p| (p.is_24h(), p.hours_24()));
        assert_eq!(clock(&dial), Some((false, 15)), "en-US: 12 h");
        lay_out(&mut dial, Locale::PtBr);
        assert_eq!(clock(&dial), Some((true, 15)), "pt-BR: 24 h");

        let mut wheel = Md3TimeField::new("Time")
            .with_time(15, 5)
            .with_style(PickerStyle::Wheel);
        wheel.open_picker();
        lay_out(&mut wheel, Locale::EnUs);
        let clock = |f: &Md3TimeField| {
            picker::<Md3TimeWheel>(f).map(|w| (w.is_24h(), w.hours_24(), w.minutes()))
        };
        assert_eq!(clock(&wheel), Some((false, 15, 5)), "en-US: 12 h");
        lay_out(&mut wheel, Locale::JaJp);
        assert_eq!(clock(&wheel), Some((true, 15, 5)), "ja-JP: 24 h");
    }

    /// The range field's picker follows the context locale, and its
    /// month title uses the locale's pattern ("2026年10月", not "10月 2026").
    #[test]
    fn range_picker_follows_the_context_locale() {
        let mut range = Md3DateRangeField::new("Period").with_range(
            CalendarDate::new(2026, 10, 1),
            CalendarDate::new(2026, 10, 15),
        );
        range.open_picker();
        lay_out(&mut range, Locale::JaJp);
        let texts = |f: &Md3DateRangeField| {
            let mut out = Vec::new();
            if let Some(p) = picker::<Md3DateRangePicker>(f) {
                let r = LayoutRect::new(0.0, 0.0, 360.0, 560.0);
                p.render_text(r, r, &ThemeManager::default(), &mut out);
            }
            out.into_iter().map(|t| t.text).collect::<Vec<_>>()
        };
        let shown = texts(&range);
        assert!(shown.iter().any(|t| t == "2026年10月"), "{shown:?}");
        assert!(
            shown.iter().any(|t| t.contains("2026/10/01")),
            "the range in the locale's format: {shown:?}"
        );
        lay_out(&mut range, Locale::EnUs);
        let shown = texts(&range);
        assert!(shown.iter().any(|t| t == "October 2026"), "{shown:?}");
    }

    /// The app's own "today" (its time zone; a fixed date in a test)
    /// reaches the pickers, also when it changes later.
    #[test]
    fn the_app_gives_today_to_the_pickers() {
        let day = CalendarDate::new(2030, 3, 4);
        let mut date = Md3DateField::new("Date").with_today(day);
        date.open_picker();
        lay_out(&mut date, Locale::PtBr);
        let calendar = picker::<Md3DatePicker>(&date).map(|p| (p.year, p.month, p.today));
        assert_eq!(calendar, Some((2030, 3, Some(day))));
        let next = CalendarDate::new(2030, 4, 1);
        date.set_today(next);
        lay_out(&mut date, Locale::PtBr);
        let calendar = picker::<Md3DatePicker>(&date).map(|p| (p.month, p.today));
        assert_eq!(calendar, Some((4, Some(next))));
        // A chosen date keeps its month; today is still marked.
        date.set_date(Some(CalendarDate::new(1990, 5, 17)));
        lay_out(&mut date, Locale::PtBr);
        let calendar = picker::<Md3DatePicker>(&date).map(|p| (p.year, p.today));
        assert_eq!(calendar, Some((1990, Some(next))));

        let mut wheel = Md3DateField::new("Date")
            .with_style(PickerStyle::Wheel)
            .with_today(day);
        wheel.open_picker();
        lay_out(&mut wheel, Locale::PtBr);
        assert_eq!(
            picker::<Md3DateWheel>(&wheel).map(Md3DateWheel::date),
            Some(day)
        );

        let mut range = Md3DateRangeField::new("Period").with_today(day);
        range.open_picker();
        lay_out(&mut range, Locale::PtBr);
        let shown = picker::<Md3DateRangePicker>(&range).map(Md3DateRangePicker::displayed_month);
        assert_eq!(shown, Some((2030, 3)));
    }

    /// Focus, one `TextInput` per character of `text`, as a keyboard types.
    fn type_text(field: &mut dyn Widget, text: &str) {
        let id = field.id();
        field.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect());
        for c in text.chars() {
            field.dispatch_event_to_target(
                id,
                &DomEvent::new(DomEventKind::TextInput(c.to_string())),
                rect(),
            );
        }
    }

    fn erase(field: &mut dyn Widget, count: usize) {
        let id = field.id();
        let backspace = DomEvent::new(DomEventKind::KeyDown {
            key_code: 8,
            shift: false,
            ctrl: false,
            alt: false,
        });
        field.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect());
        for _ in 0..count {
            field.dispatch_event_to_target(id, &backspace, rect());
        }
    }

    fn blur(field: &mut dyn Widget) {
        let id = field.id();
        field.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Blur), rect());
    }

    /// Typing "17/05/1990" one key at a time reports only the whole
    /// date (not 2001, 2019 or 0199 on the way), and erasing it reports the
    /// clear.
    #[test]
    fn typed_date_reports_only_the_whole_date_and_the_clear() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (log, cleared) = (seen.clone(), seen.clone());
        let mut field = Md3DateField::new("Date")
            .with_on_change(move |d| log.borrow_mut().push(Some(d)))
            .with_on_clear(move || cleared.borrow_mut().push(None));
        lay_out(&mut field, Locale::PtBr);
        type_text(&mut field, "17/05/1990");
        assert_eq!(
            seen.borrow().as_slice(),
            &[Some(CalendarDate::new(1990, 5, 17))]
        );
        assert_eq!(field.date(), Some(CalendarDate::new(1990, 5, 17)));
        blur(&mut field);
        assert_eq!(seen.borrow().len(), 1, "blur does not repeat the same date");
        erase(&mut field, 10);
        assert_eq!(field.text(), "");
        assert_eq!(field.date(), None);
        assert_eq!(seen.borrow().last(), Some(&None), "clearing is reported");
        assert_eq!(seen.borrow().len(), 2);
    }

    /// A short form ("5/2/24", a one-digit day at the end in
    /// ja-JP) is only taken on commit: Enter or blur.
    #[test]
    fn a_short_typed_date_is_taken_on_enter_or_blur() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let mut field = Md3DateField::new("Date").with_on_change(move |d| log.borrow_mut().push(d));
        lay_out(&mut field, Locale::PtBr);
        type_text(&mut field, "5/2/24");
        assert!(seen.borrow().is_empty(), "the year can still grow");
        assert!(!field.is_invalid(), "text on its way is not an error");
        let id = field.id();
        let enter = DomEvent::new(DomEventKind::KeyDown {
            key_code: 13,
            shift: false,
            ctrl: false,
            alt: false,
        });
        field.dispatch_event_to_target(id, &enter, rect());
        assert_eq!(seen.borrow().as_slice(), &[CalendarDate::new(2024, 2, 5)]);
        let rules = DateRules::default();
        assert!(!typed_date_complete(
            &CalendarLocale::for_locale(Locale::JaJp),
            &rules,
            "2026/10/1"
        ));
        assert!(typed_date_complete(
            &CalendarLocale::for_locale(Locale::JaJp),
            &rules,
            "2026/10/15"
        ));
    }

    /// "15:0" is not 15:00 yet; "15:05" is reported once; in en-US
    /// "3:05" waits for the period.
    #[test]
    fn typed_time_reports_only_the_whole_time_and_the_clear() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (log, cleared) = (seen.clone(), seen.clone());
        let mut field = Md3TimeField::new("Time")
            .with_on_change(move |h, m| log.borrow_mut().push(Some((h, m))))
            .with_on_clear(move || cleared.borrow_mut().push(None));
        type_text(&mut field, "15:05");
        assert_eq!(seen.borrow().as_slice(), &[Some((15, 5))]);
        erase(&mut field, 5);
        assert_eq!(seen.borrow().as_slice(), &[Some((15, 5)), None]);
        assert!(!typed_time_complete(Locale::EnUs, "3:05"));
        assert!(typed_time_complete(Locale::EnUs, "3:05 PM"));
        assert!(typed_time_complete(Locale::EnUs, "15:05"));
        assert!(typed_time_complete(Locale::PtBr, "3:05"));
        assert!(!typed_time_complete(Locale::PtBr, "15:0"));
        assert!(!typed_time_complete(Locale::PtBr, "15:"));
    }

    /// While the end of the range is typed, "15/10/20" (2020) is
    /// not reported; only the whole range, then the clear.
    #[test]
    fn typed_range_reports_only_the_whole_range_and_the_clear() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (log, cleared) = (seen.clone(), seen.clone());
        let mut field = Md3DateRangeField::new("Period")
            .with_on_change(move |a, b| log.borrow_mut().push(Some((a, b))))
            .with_on_clear(move || cleared.borrow_mut().push(None));
        let text = "01/10/2000 – 15/10/2001";
        lay_out(&mut field, Locale::PtBr);
        type_text(&mut field, text);
        assert_eq!(
            seen.borrow().as_slice(),
            &[Some((
                CalendarDate::new(2000, 10, 1),
                CalendarDate::new(2001, 10, 15)
            ))]
        );
        erase(&mut field, text.chars().count());
        assert_eq!(seen.borrow().last(), Some(&None));
        assert_eq!(seen.borrow().len(), 2);
    }

    #[test]
    fn time_text_follows_the_locale() {
        assert_eq!(format_time(Locale::PtBr, 15, 5), "15:05");
        assert_eq!(format_time(Locale::EnUs, 15, 5), "3:05 PM");
        assert_eq!(format_time(Locale::EnUs, 0, 0), "12:00 AM");
        // The CLDR short time (`H:mm`) in ja-JP and es-ES.
        assert_eq!(format_time(Locale::JaJp, 9, 30), "9:30");
        assert_eq!(format_time(Locale::EsEs, 9, 30), "9:30");
        assert_eq!(format_time(Locale::DeDe, 9, 30), "09:30");
        assert_eq!(format_time(Locale::FrFr, 9, 30), "09:30");
        assert_eq!(format_time(Locale::PtBr, 99, 99), "23:59");
        // What it writes reads back.
        for locale in Locale::ALL {
            let text = format_time(locale, 9, 30);
            assert_eq!(parse_time(&text), Some((9, 30)), "{locale:?}: {text}");
        }
    }

    #[test]
    fn typed_time_is_read_in_both_clocks() {
        assert_eq!(parse_time("15:05"), Some((15, 5)));
        assert_eq!(parse_time("9:5"), Some((9, 5)));
        assert_eq!(parse_time("3:05 PM"), Some((15, 5)));
        assert_eq!(parse_time("12:00am"), Some((0, 0)));
        assert_eq!(parse_time("14h30"), Some((14, 30)));
        assert_eq!(parse_time("25:00"), None);
        assert_eq!(parse_time("13:00 PM"), None);
        assert_eq!(parse_time("abc"), None);
    }

    #[test]
    fn date_hint_shows_the_expected_format() {
        let hint = |locale| date_hint(&CalendarLocale::for_locale(locale), UiStrings::of(locale));
        assert_eq!(hint(Locale::PtBr), "dd/mm/aaaa");
        // Each language's letters, in its order.
        assert_eq!(hint(Locale::EnUs), "mm/dd/yyyy");
        assert_eq!(hint(Locale::JaJp), "yyyy/mm/dd");
        assert_eq!(hint(Locale::DeDe), "TT.MM.JJJJ");
        assert_eq!(hint(Locale::FrFr), "jj/mm/aaaa");
    }

    #[test]
    fn range_text_is_read_back() {
        let pt = CalendarLocale::for_locale(Locale::PtBr);
        let (a, b) = (
            CalendarDate::new(2026, 10, 1),
            CalendarDate::new(2026, 10, 15),
        );
        let text = format_range(&pt, a, b);
        assert_eq!(text, "01/10/2026 – 15/10/2026");
        assert_eq!(parse_range(&pt, &text), Some((a, b)));
        assert_eq!(parse_range(&pt, "01/10/2026 - 15/10/2026"), Some((a, b)));
        assert_eq!(
            parse_range(&pt, "15/10/2026 – 01/10/2026"),
            None,
            "end before start"
        );
        assert_eq!(parse_range(&pt, "01/10/2026"), None);
    }

    /// Lays the field out again and reads the error under it.
    fn error_after_layout(field: &mut dyn Widget) -> Option<String> {
        lay_out(field, Locale::EnUs);
        field
            .as_any()
            .downcast_ref::<Md3DateField>()
            .map(|f| f.field())
            .or_else(|| {
                field
                    .as_any()
                    .downcast_ref::<Md3DateRangeField>()
                    .map(|f| f.field())
            })
            .and_then(|f| f.owner_error().map(str::to_owned))
    }

    /// A typed date outside the limits is not taken, and the error says
    /// why, in the interface language (not the expected format).
    #[test]
    fn typed_date_outside_the_limits_gives_the_reason() {
        let d = CalendarDate::new;
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let mut field = Md3DateField::new("Date")
            .with_min_date(d(2026, 1, 10))
            .with_max_date(d(2026, 1, 20))
            .with_date_unavailable(|date| date.day == 15)
            .with_on_change(move |v| log.borrow_mut().push(v));
        lay_out(&mut field, Locale::EnUs);
        let strings = UiStrings::of(Locale::EnUs);
        for (text, reason) in [
            ("01/05/2026", strings.date_before_min),
            ("01/25/2026", strings.date_after_max),
            ("01/15/2026", strings.date_unavailable),
        ] {
            type_text(&mut field, text);
            assert!(field.is_invalid(), "{text}");
            assert_eq!(field.date(), None, "{text}");
            assert_eq!(error_after_layout(&mut field).as_deref(), Some(reason));
            erase(&mut field, 10);
        }
        // A text the format does not read still shows the format.
        type_text(&mut field, "13/45/2026");
        assert_eq!(
            error_after_layout(&mut field).as_deref(),
            Some("mm/dd/yyyy")
        );
        erase(&mut field, 10);
        type_text(&mut field, "01/12/2026");
        assert_eq!(error_after_layout(&mut field), None);
        assert!(!field.is_invalid());
        assert_eq!(seen.borrow().as_slice(), &[d(2026, 1, 12)]);
        assert_eq!(field.min_date(), Some(d(2026, 1, 10)));
        assert_eq!(field.max_date(), Some(d(2026, 1, 20)));
    }

    /// The year range is a limit too: a typed date outside it is not taken.
    #[test]
    fn typed_date_outside_the_year_range_is_rejected() {
        let mut field = Md3DateField::new("Date").with_year_range(2010, 2000);
        assert_eq!(field.year_range(), (2000, 2010));
        lay_out(&mut field, Locale::EnUs);
        type_text(&mut field, "01/01/2020");
        assert_eq!(field.date(), None);
        assert_eq!(
            error_after_layout(&mut field).as_deref(),
            Some(UiStrings::of(Locale::EnUs).date_after_max)
        );
    }

    /// A typed range across an unavailable day is rejected unless the
    /// field allows it; an end outside the limits gives its reason.
    #[test]
    fn typed_range_respects_unavailable_days() {
        let d = CalendarDate::new;
        let strings = UiStrings::of(Locale::EnUs);
        let mut field = Md3DateRangeField::new("Stay").with_date_unavailable(|date| date.day == 15);
        lay_out(&mut field, Locale::EnUs);
        type_text(&mut field, "01/10/2026 – 01/20/2026");
        assert_eq!(field.range(), None);
        assert_eq!(
            error_after_layout(&mut field).as_deref(),
            Some(strings.date_unavailable)
        );

        let mut field = Md3DateRangeField::new("Stay")
            .with_date_unavailable(|date| date.day == 15)
            .with_allow_unavailable_in_range(true)
            .with_min_date(d(2026, 1, 5));
        lay_out(&mut field, Locale::EnUs);
        type_text(&mut field, "01/10/2026 – 01/20/2026");
        assert_eq!(field.range(), Some((d(2026, 1, 10), d(2026, 1, 20))));
        erase(&mut field, 30);
        type_text(&mut field, "01/01/2026 – 01/20/2026");
        assert_eq!(
            error_after_layout(&mut field).as_deref(),
            Some(strings.date_before_min)
        );
    }

    /// The field passes its limits, year range and first day of the week
    /// on to the picker it opens.
    #[test]
    fn fields_pass_their_rules_to_the_pickers() {
        let d = CalendarDate::new;
        let mut field = Md3DateField::new("Date")
            .with_min_date(d(2026, 3, 1))
            .with_year_range(2000, 2030)
            .with_first_weekday(1)
            .with_today(d(2026, 1, 5));
        field.open_picker();
        lay_out(&mut field, Locale::EnUs);
        let p = picker::<Md3DatePicker>(&field).map(|p| {
            (
                p.min_date(),
                p.year_range(),
                p.locale.first_weekday,
                (p.year, p.month),
            )
        });
        // Today is before the earliest date: the calendar opens on March.
        assert_eq!(p, Some((Some(d(2026, 3, 1)), (2000, 2030), 1, (2026, 3))));

        let mut wheel = Md3DateField::new("Date")
            .with_style(PickerStyle::Wheel)
            .with_max_date(d(2026, 1, 3))
            .with_today(d(2026, 1, 5));
        wheel.open_picker();
        lay_out(&mut wheel, Locale::EnUs);
        assert_eq!(
            picker::<Md3DateWheel>(&wheel).map(Md3DateWheel::date),
            Some(d(2026, 1, 3))
        );

        let mut range = Md3DateRangeField::new("Stay")
            .with_max_date(d(2026, 1, 20))
            .with_year_range(2020, 2026);
        range.open_picker();
        lay_out(&mut range, Locale::EnUs);
        let p = picker::<Md3DateRangePicker>(&range).map(|p| {
            (
                p.max_date(),
                p.year_range(),
                p.is_date_allowed(d(2026, 1, 21)),
            )
        });
        assert_eq!(p, Some((Some(d(2026, 1, 20)), (2020, 2026), false)));
    }

    /// With a calendar system the field writes and reads its text in it;
    /// the value stays Gregorian.
    #[test]
    fn field_text_follows_the_calendar_system() {
        let mut field = Md3DateField::new("Date")
            .with_calendar(CalendarKind::Hebrew)
            .with_date(CalendarDate::new(2024, 9, 4));
        lay_out(&mut field, Locale::EnUs);
        // 1 Elul 5784, the 13th month of a leap year.
        assert_eq!(field.text(), "13/01/5784");
        assert_eq!(field.calendar(), CalendarKind::Hebrew);
        let mut field = Md3DateField::new("Date").with_calendar(CalendarKind::Hebrew);
        lay_out(&mut field, Locale::EnUs);
        type_text(&mut field, "01/01/5785");
        // 1 Tishri 5785 (Rosh Hashanah).
        assert_eq!(field.date(), Some(CalendarDate::new(2024, 10, 3)));
        field.open_picker();
        lay_out(&mut field, Locale::EnUs);
        assert_eq!(
            picker::<Md3DatePicker>(&field).map(|p| (p.calendar(), p.year, p.month)),
            Some((CalendarKind::Hebrew, 5785, 1))
        );
    }

    /// The time field has the time limits: it passes them to its picker
    /// (dial and wheel), and a typed time outside them is not taken, with
    /// the reason under the field.
    #[test]
    fn time_field_has_time_limits() {
        let strings = UiStrings::of(Locale::PtBr);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let mut field = Md3TimeField::new("Time")
            .with_min_time((9, 0))
            .with_max_time((17, 0))
            .with_minute_step(15)
            .with_on_change(move |h, m| log.borrow_mut().push((h, m)));
        assert_eq!(
            (field.min_time(), field.max_time(), field.minute_step()),
            (Some((9, 0)), Some((17, 0)), 15)
        );
        lay_out(&mut field, Locale::PtBr);
        let error = |f: &mut Md3TimeField| {
            lay_out(f, Locale::PtBr);
            f.field().owner_error().map(str::to_owned)
        };
        for (text, reason) in [
            ("08:45", strings.time_before_min),
            ("17:15", strings.time_after_max),
            ("10:05", strings.time_off_step),
        ] {
            type_text(&mut field, text);
            assert_eq!(field.time(), None, "{text}");
            assert!(field.is_invalid(), "{text}");
            assert_eq!(error(&mut field).as_deref(), Some(reason), "{text}");
            erase(&mut field, 5);
        }
        type_text(&mut field, "10:15");
        assert_eq!(field.time(), Some((10, 15)));
        assert_eq!(error(&mut field), None);
        assert_eq!(seen.borrow().as_slice(), &[(10, 15)]);

        field.open_picker();
        lay_out(&mut field, Locale::PtBr);
        assert_eq!(
            picker::<Md3TimePicker>(&field).map(Md3TimePicker::time_limits),
            Some(field.time_limits())
        );
        let mut wheel = Md3TimeField::new("Time")
            .with_style(PickerStyle::Wheel)
            .with_time_limits(TimeLimits::new().with_min((9, 0)).with_minute_step(30))
            .with_time(7, 0);
        wheel.open_picker();
        lay_out(&mut wheel, Locale::PtBr);
        let shown = picker::<Md3TimeWheel>(&wheel).map(|w| (w.time_limits(), w.hours_24()));
        assert_eq!(shown, Some((wheel.time_limits(), 9)));
        // A change of the limits reaches the open picker.
        wheel.set_time_limits(TimeLimits::new().with_minute_step(45));
        lay_out(&mut wheel, Locale::PtBr);
        assert_eq!(
            picker::<Md3TimeWheel>(&wheel).map(Md3TimeWheel::minute_step),
            Some(45)
        );
    }

    /// The date fields have the whole calendar settings (builder, setter
    /// and getter), and pass them to the picker they open.
    #[test]
    fn date_fields_have_the_calendar_settings() {
        let mut field = Md3DateField::new("Date");
        lay_out(&mut field, Locale::EnUs);
        assert_eq!(field.first_weekday(), 0, "the locale's");
        field.set_first_weekday(9);
        field.set_year_range(2030, 2020);
        field.set_calendar(CalendarKind::Persian);
        assert_eq!(
            (field.first_weekday(), field.year_range(), field.calendar()),
            (2, (2020, 2030), CalendarKind::Persian)
        );
        field.open_picker();
        lay_out(&mut field, Locale::EnUs);
        let p = picker::<Md3DatePicker>(&field)
            .map(|p| (p.first_weekday(), p.year_range(), p.calendar()));
        assert_eq!(p, Some((2, (2020, 2030), CalendarKind::Persian)));

        let mut wheel = Md3DateField::new("Date")
            .with_style(PickerStyle::Wheel)
            .with_calendar(CalendarKind::Hebrew);
        wheel.open_picker();
        lay_out(&mut wheel, Locale::EnUs);
        assert_eq!(
            picker::<Md3DateWheel>(&wheel).map(Md3DateWheel::calendar),
            Some(CalendarKind::Hebrew)
        );

        let mut range = Md3DateRangeField::new("Stay");
        range.set_first_weekday(1);
        range.set_year_range(2000, 2010);
        range.set_calendar(CalendarKind::Hebrew);
        range.set_allow_unavailable_in_range(true);
        assert!(range.allows_unavailable_in_range());
        range.open_picker();
        lay_out(&mut range, Locale::EnUs);
        let p = picker::<Md3DateRangePicker>(&range).map(|p| {
            (
                p.first_weekday(),
                p.year_range(),
                p.calendar(),
                p.allows_unavailable_in_range(),
            )
        });
        assert_eq!(p, Some((1, (2000, 2010), CalendarKind::Hebrew, true)));
    }

    /// The date, time and range fields take the app's validators on their
    /// text; the field's own error (format, limits) wins over theirs.
    #[test]
    fn delegating_fields_take_validators_after_their_own_errors() {
        let strings = UiStrings::of(Locale::EnUs);
        let shown = |f: &mut dyn Widget, inner: &dyn Fn(&dyn Widget) -> Option<String>| {
            lay_out(f, Locale::EnUs);
            inner(f)
        };
        let date_error = |w: &dyn Widget| {
            w.as_any()
                .downcast_ref::<Md3DateField>()
                .and_then(|f| f.field().validation_error().map(str::to_owned))
        };
        let mut date = Md3DateField::new("Date")
            .with_max_date(CalendarDate::new(2026, 1, 20))
            .with_validator(|text| text.contains("/13/").then(|| "No 13th".to_owned()));
        lay_out(&mut date, Locale::EnUs);
        type_text(&mut date, "01/13/2026");
        blur(&mut date);
        assert_eq!(date.date(), Some(CalendarDate::new(2026, 1, 13)));
        assert!(date.is_invalid());
        assert_eq!(shown(&mut date, &date_error).as_deref(), Some("No 13th"));
        erase(&mut date, 10);
        type_text(&mut date, "02/13/2026");
        blur(&mut date);
        assert_eq!(
            shown(&mut date, &date_error).as_deref(),
            Some(strings.date_after_max),
            "the limit error wins"
        );

        let time_error = |w: &dyn Widget| {
            w.as_any()
                .downcast_ref::<Md3TimeField>()
                .and_then(|f| f.field().validation_error().map(str::to_owned))
        };
        let mut time = Md3TimeField::new("Time")
            .with_max_time((18, 0))
            .with_validator(|text| text.starts_with("12").then(|| "Lunch".to_owned()));
        lay_out(&mut time, Locale::PtBr);
        type_text(&mut time, "12:30");
        blur(&mut time);
        assert!(time.is_invalid());
        assert_eq!(shown(&mut time, &time_error).as_deref(), Some("Lunch"));

        let range_error = |w: &dyn Widget| {
            w.as_any()
                .downcast_ref::<Md3DateRangeField>()
                .and_then(|f| f.field().validation_error().map(str::to_owned))
        };
        let mut range = Md3DateRangeField::new("Stay")
            .with_validator(|text| text.contains("2025").then(|| "Not 2025".to_owned()));
        lay_out(&mut range, Locale::EnUs);
        type_text(&mut range, "01/10/2025 – 01/20/2025");
        blur(&mut range);
        assert!(range.is_invalid());
        assert_eq!(shown(&mut range, &range_error).as_deref(), Some("Not 2025"));
        erase(&mut range, 30);
        type_text(&mut range, "01/20/2025 – 01/10/2025");
        blur(&mut range);
        assert_eq!(
            shown(&mut range, &range_error).as_deref(),
            Some("mm/dd/yyyy – mm/dd/yyyy"),
            "the format error wins"
        );
    }

    /// Era years (ROC "115", Japanese "12") count as whole once no further
    /// digit gives another date inside the bounds: the date is taken
    /// while typing, without Enter.
    #[test]
    fn typed_era_dates_are_taken_once_whole() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let mut roc = Md3DateField::new("Date")
            .with_calendar(CalendarKind::Roc)
            .with_on_change(move |d| log.borrow_mut().push(d));
        lay_out(&mut roc, Locale::EnUs);
        type_text(&mut roc, "05/20/11");
        assert_eq!(roc.date(), None, "11 can still grow into 110 to 119");
        type_text(&mut roc, "5");
        assert_eq!(roc.date(), Some(CalendarDate::new(2026, 5, 20)));
        assert_eq!(seen.borrow().as_slice(), &[CalendarDate::new(2026, 5, 20)]);

        let mut japanese = Md3DateField::new("Date").with_calendar(CalendarKind::Japanese);
        lay_out(&mut japanese, Locale::EnUs);
        type_text(&mut japanese, "05/20/12");
        // Reiwa 12; Reiwa 120 and above are after the year range.
        assert_eq!(japanese.date(), Some(CalendarDate::new(2030, 5, 20)));
    }
}
