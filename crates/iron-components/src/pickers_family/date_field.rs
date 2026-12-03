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
use md3_design::motion::CalendarDate;
use md3_icons::Md3IconPaths;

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
            &field.label(),
            field.support_text(),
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
            return popover.layout(engine, ctx);
        }
        let key = Self::key(popover.anchor());
        self.keyed.set(key);
        let style = iron_engine_core::css::flexbox::FlexDivStyle::col();
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = popover.layout(engine, ctx);
        self.retained.record(engine, start, node, ctx, &style, key)
    }
}

type TimeCallback = Rc<RefCell<Option<Rc<dyn Fn(u32, u32)>>>>;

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
                self.commit_typed();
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
                self.commit_typed();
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

/// Applies `typed` to the field's `value` and error flag. The value changes,
/// and `report` is called, only for a new whole value (`Some`) or for the
/// clear (`None`): half-typed text reports nothing.
fn apply_typed<T: Copy + PartialEq + 'static>(
    typed: Typed<T>,
    value: Signal<Option<T>>,
    invalid: Signal<bool>,
    report: impl Fn(Option<T>),
) {
    let current = value.try_get().flatten();
    match typed {
        Typed::Invalid => invalid.set(true),
        Typed::Pending => invalid.set(false),
        Typed::Empty => {
            invalid.set(false);
            if current.is_some() {
                value.set(None);
                report(None);
            }
        }
        Typed::Value(v) => {
            invalid.set(false);
            if current != Some(v) {
                value.set(Some(v));
                report(Some(v));
            }
        }
    }
}

/// The last field of a typed short date is full in the locale's order: a
/// four-digit year, or a two-digit day in year-month-day order.
fn typed_date_complete(calendar: &CalendarLocale, typed: &str) -> bool {
    let last = typed
        .trim()
        .rsplit([calendar.date_separator, '/', '-', '.', ' '])
        .find(|part| !part.is_empty())
        .unwrap_or("");
    let width = match calendar.date_order {
        DateOrder::YearMonthDay => 2,
        DateOrder::DayMonthYear | DateOrder::MonthDayYear => 4,
    };
    last.len() == width
}

/// Reads a typed date (see [`Typed`]).
fn read_date(calendar: &CalendarLocale, typed: &str, commit: bool) -> Typed<CalendarDate> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Typed::Empty;
    }
    match DateFormat::short(calendar).parse(typed) {
        None => Typed::Invalid,
        Some(d) if commit || typed_date_complete(calendar, typed) => Typed::Value(d),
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

/// Reads a typed time (see [`Typed`]).
fn read_time(locale: Locale, typed: &str, commit: bool) -> Typed<(u32, u32)> {
    if typed.trim().is_empty() {
        return Typed::Empty;
    }
    match parse_time(typed) {
        None => Typed::Invalid,
        Some(t) if commit || typed_time_complete(locale, typed) => Typed::Value(t),
        Some(_) => Typed::Pending,
    }
}

/// Reads a typed range (see [`Typed`]): whole once its end date is.
fn read_range(
    calendar: &CalendarLocale,
    typed: &str,
    commit: bool,
) -> Typed<(CalendarDate, CalendarDate)> {
    if typed.trim().is_empty() {
        return Typed::Empty;
    }
    match parse_range(calendar, typed) {
        None => Typed::Invalid,
        Some(r)
            if commit
                || split_range(typed)
                    .is_some_and(|(_, end)| typed_date_complete(calendar, end)) =>
        {
            Typed::Value(r)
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
    invalid: Signal<bool>,
    calendar: Rc<RefCell<CalendarLocale>>,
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
    /// Fixed id (for example `WidgetId::from_key`) of the field: an app
    /// that rebuilds it keeps the focus and the open picker.
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.popover.anchor_mut().id = id;
        self
    }

    /// Empty field with the label `label` and the classic picker (calendar).
    pub fn new(label: impl Into<String>) -> Self {
        let calendar = CalendarLocale::for_locale(Locale::default());
        let text = Signal::new(String::new());
        let date = Signal::new(None);
        let invalid = Signal::new(false);
        let calendar = Rc::new(RefCell::new(calendar));
        let on_change: DateCallback = Rc::default();
        let on_clear: ClearCallback = Rc::default();
        let controller = PopoverController::new();
        let field = date_text_field(
            label.into(),
            text,
            date,
            invalid,
            calendar.clone(),
            (on_change.clone(), on_clear.clone()),
            controller.clone(),
        );
        let today = Signal::new(utc_today());
        let content = date_content(
            PickerStyle::Classic,
            text,
            (date, today),
            invalid,
            calendar.clone(),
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
                self.calendar.clone(),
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
        let typed = read_date(&self.calendar.borrow(), &self.text(), true);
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
        self.invalid.set(false);
        self.text.set(text);
    }

    /// The typed text is not a date in the language's format.
    pub fn is_invalid(&self) -> bool {
        self.invalid.try_get().unwrap_or(false)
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
}

/// The text field: calendar icon and reading of the typed text.
fn date_text_field(
    label: String,
    text: Signal<String>,
    date: Signal<Option<CalendarDate>>,
    invalid: Signal<bool>,
    calendar: Rc<RefCell<CalendarLocale>>,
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
            let typed = read_date(&calendar.borrow(), typed, false);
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
fn date_content(
    style: PickerStyle,
    text: Signal<String>,
    dates: (Signal<Option<CalendarDate>>, Signal<CalendarDate>),
    invalid: Signal<bool>,
    calendar: Rc<RefCell<CalendarLocale>>,
    on_change: DateCallback,
    controller: PopoverController,
) -> Box<dyn Widget> {
    let (date, today) = dates;
    // Choice in the picker: stores the date and the formatted text, and reports it.
    let pick = {
        let calendar = calendar.clone();
        Rc::new(move |d: CalendarDate, close: bool| {
            date.set(Some(d));
            invalid.set(false);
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
    // The field's date and today, read together: one declared input.
    let read = move || {
        (
            date.try_get().flatten(),
            today.try_get().unwrap_or_else(utc_today),
        )
    };
    match style {
        PickerStyle::Classic => {
            let pick = pick.clone();
            let picker = Md3DatePicker::new(initial.year, initial.month)
                .with_locale(calendar.borrow().clone())
                .with_today(now)
                .with_on_date_selected(move |d| pick(d, true));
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
                    .with_layout_input(read, |p: &mut Md3DatePicker, (current, now)| {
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
            // Declared inputs, as in the calendar above.
            Box::new(
                StateObserver::new(wheel, |_| {})
                    .with_layout_context(move |w: &mut Md3DateWheel, _| {
                        w.set_locale(calendar.borrow().clone());
                    })
                    .with_layout_input(read, |w: &mut Md3DateWheel, (current, now)| {
                        let d = current.unwrap_or(now);
                        if w.date() != d {
                            w.set_date(d);
                        }
                    }),
            )
        }
    }
}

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
            *self.calendar.borrow_mut() = CalendarLocale::for_locale(ctx.locale);
            if let Some(d) = self.date.try_get().flatten() {
                self.text.set(short_date(&self.calendar.borrow(), d));
            }
        }
        // The error shows the expected format, such as "dd/mm/yyyy".
        let error = self
            .invalid
            .try_get()
            .unwrap_or(false)
            .then(|| date_hint(&self.calendar.borrow(), ctx.strings()));
        let label = self.calendar.borrow().picker_label.clone();
        let field = self.popover.anchor_mut();
        if field.error_text() != error.as_deref() {
            field.set_error_text(error);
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
    invalid: Signal<bool>,
    locale: Rc<RefCell<Locale>>,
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
    /// Fixed id (for example `WidgetId::from_key`) of the field: an app
    /// that rebuilds it keeps the focus and the open picker.
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.popover.anchor_mut().id = id;
        self
    }

    /// Empty field with the label `label` and the classic picker (clock face).
    pub fn new(label: impl Into<String>) -> Self {
        let text = Signal::new(String::new());
        let time = Signal::new(None);
        let invalid = Signal::new(false);
        let locale = Rc::new(RefCell::new(Locale::default()));
        let on_change: TimeCallback = Rc::default();
        let on_clear: ClearCallback = Rc::default();
        let controller = PopoverController::new();
        let field = time_text_field(
            label.into(),
            text,
            time,
            invalid,
            locale.clone(),
            (on_change.clone(), on_clear.clone()),
            controller.clone(),
        );
        let content = time_content(
            PickerStyle::Classic,
            text,
            time,
            invalid,
            locale.clone(),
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
                self.locale.clone(),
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
    /// 12-hour clock; on Enter or blur, any time it reads).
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
        let typed = read_time(*self.locale.borrow(), &self.text(), true);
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
        self.invalid.set(false);
        self.text
            .set(time.map_or_else(String::new, |(h, m)| format_time(locale, h, m)));
    }

    /// The typed text is not a time.
    pub fn is_invalid(&self) -> bool {
        self.invalid.try_get().unwrap_or(false)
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
}

fn time_text_field(
    label: String,
    text: Signal<String>,
    time: Signal<Option<(u32, u32)>>,
    invalid: Signal<bool>,
    locale: Rc<RefCell<Locale>>,
    callbacks: (TimeCallback, ClearCallback),
    controller: PopoverController,
) -> Md3TextField {
    Md3TextField::new(label)
        .with_value(text)
        .with_trailing_icon(Md3IconPaths::ACCESS_TIME, "", move || controller.toggle())
        .with_on_change(move |typed| {
            let typed = read_time(*locale.borrow(), typed, false);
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

fn time_content(
    style: PickerStyle,
    text: Signal<String>,
    time: Signal<Option<(u32, u32)>>,
    invalid: Signal<bool>,
    locale: Rc<RefCell<Locale>>,
    on_change: TimeCallback,
) -> Box<dyn Widget> {
    let pick = {
        let locale = locale.clone();
        Rc::new(move |h: u32, m: u32| {
            time.set(Some((h, m)));
            invalid.set(false);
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
                    .with_layout_input(
                        move || time.try_get().flatten(),
                        |p: &mut Md3TimePicker, current| {
                            if let Some((h, m)) = current {
                                if p.hours_24() != h {
                                    p.set_hours_24(h);
                                }
                                if p.minutes != m {
                                    p.set_minutes(m);
                                }
                            }
                        },
                    ),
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
                    .with_layout_input(
                        move || time.try_get().flatten(),
                        |w: &mut Md3TimeWheel, current| {
                            if let Some((h, m)) = current {
                                if (w.hours_24(), w.minutes()) != (h, m) {
                                    w.set_time(h, m);
                                }
                            }
                        },
                    ),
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
        let hint = iron_engine_core::locale::TimeFormat::short(ctx.locale).input_hint();
        let error = self
            .invalid
            .try_get()
            .unwrap_or(false)
            .then(|| hint.to_string());
        let field = self.popover.anchor_mut();
        if field.error_text() != error.as_deref() {
            field.set_error_text(error);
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
    invalid: Signal<bool>,
    calendar: Rc<RefCell<CalendarLocale>>,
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
    /// Fixed id (for example `WidgetId::from_key`) of the field: an app
    /// that rebuilds it keeps the focus and the open picker.
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.popover.anchor_mut().id = id;
        self
    }

    /// Empty field with the label `label`.
    pub fn new(label: impl Into<String>) -> Self {
        let text = Signal::new(String::new());
        let range = Signal::new(None);
        let today = Signal::new(utc_today());
        let invalid = Signal::new(false);
        let calendar = Rc::new(RefCell::new(CalendarLocale::for_locale(Locale::default())));
        let on_change: RangeCallback = Rc::default();
        let on_clear: ClearCallback = Rc::default();
        let controller = PopoverController::new();
        let field = {
            let calendar = calendar.clone();
            let callbacks = (on_change.clone(), on_clear.clone());
            let controller = controller.clone();
            let open_label = calendar.borrow().picker_label.clone();
            Md3TextField::new(label.into())
                .with_value(text)
                .with_trailing_icon(Md3IconPaths::CALENDAR_TODAY, open_label, move || {
                    controller.toggle()
                })
                .with_on_change(move |typed| {
                    let typed = read_range(&calendar.borrow(), typed, false);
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
                        invalid.set(false);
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
            StateObserver::new(picker, |_| {})
                .with_layout_context(move |p: &mut Md3DateRangePicker, _| {
                    p.set_locale(context_calendar.borrow().clone());
                })
                .with_layout_input(
                    move || {
                        (
                            range.try_get().flatten(),
                            today.try_get().unwrap_or_else(utc_today),
                        )
                    },
                    |p: &mut Md3DateRangePicker, (current, now)| {
                        p.set_today(Some(now));
                        match current {
                            Some((a, b)) => p.set_range(Some(a), Some(b)),
                            None if p.start().is_none() => p.set_month(now.year, now.month),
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
        let typed = read_range(&self.calendar.borrow(), &self.text(), true);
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
        self.invalid.set(false);
        self.text.set(text);
    }

    /// The typed text is not a range in the language's format.
    pub fn is_invalid(&self) -> bool {
        self.invalid.try_get().unwrap_or(false)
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
            *self.calendar.borrow_mut() = CalendarLocale::for_locale(ctx.locale);
            if let Some((a, b)) = self.range.try_get().flatten() {
                self.text.set(format_range(&self.calendar.borrow(), a, b));
            }
        }
        let error = self.invalid.try_get().unwrap_or(false).then(|| {
            let hint = date_hint(&self.calendar.borrow(), ctx.strings());
            format!("{hint}{RANGE_SEPARATOR}{hint}")
        });
        let label = self.calendar.borrow().picker_label.clone();
        let field = self.popover.anchor_mut();
        if field.error_text() != error.as_deref() {
            field.set_error_text(error);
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
        assert!(!typed_date_complete(
            &CalendarLocale::for_locale(Locale::JaJp),
            "2026/10/1"
        ));
        assert!(typed_date_complete(
            &CalendarLocale::for_locale(Locale::JaJp),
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
}
