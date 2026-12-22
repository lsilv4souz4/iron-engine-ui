//! # Number field
//!
//! [`Md3NumberField`]: MD3 spinbutton over a [`Md3TextField`], with range,
//! step, minus and plus buttons and a local [`NumberFormat`] (currency, percent).

use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode, AccessibleRange};
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::widget::{EventResponse, Widget, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, NumberFormat, UiStrings};
use iron_engine_core::text::edit::InputFilter;

use super::inputs::{Md3TextField, TextFieldVariant, TrailingAction};
use crate::widget_kit::expressive_support::{
    key_code, KEY_DOWN, KEY_END, KEY_ENTER, KEY_HOME, KEY_PAGE_DOWN, KEY_PAGE_UP, KEY_UP,
};

/// Material Symbols "remove" (the minus button).
const ICON_REMOVE: &str = "M19 13H5v-2h14v2z";
type ValueCallback = std::rc::Rc<dyn Fn(f64)>;

/// MD3 number field, `SpinButton` role (APG).
///
/// - Range ([`with_range`](Self::with_range)) and step
///   ([`with_step`](Self::with_step)); the committed value is rounded to the
///   step (from the minimum, if any) and clamped to the range.
/// - Local [`NumberFormat`] ([`with_format`](Self::with_format)): the editable
///   text uses the locale's separators; the format's prefix and suffix
///   (R$, %, €) appear as the field's prefix/suffix. "1.234,5" in pt-BR is
///   1234.5.
/// - APG keyboard: ↑/↓ one step, PageUp/PageDown 10 steps, Home/End minimum and
///   maximum (when defined), Enter commits. Blur also commits.
/// - − and + buttons (24 dp icons, 48 dp targets) at the ends of the field.
/// - `on_change(f64)` only for values committed by the user that changed.
/// - Text that is not a number: invalid state (the invalid-number error text).
///
/// ```
/// use iron_controls::number_field::Md3NumberField;
/// use iron_engine_core::locale::{Locale, NumberFormat};
/// let price = Md3NumberField::new("Price", 49.9)
///     .with_range(0.0, 1000.0)
///     .with_step(0.01)
///     .with_format(NumberFormat::currency(Locale::PtBr));
/// assert_eq!(price.text(), "49,90");
/// ```
pub struct Md3NumberField {
    field: Md3TextField,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    format: NumberFormat,
    /// The editable text format: `format` without prefix and suffix.
    bare: NumberFormat,
    buttons: bool,
    /// Icon at the start while the − and + buttons are off (the −
    /// button takes that place while they are on).
    leading_icon: Option<&'static str>,
    increment_id: WidgetId,
    decrement_id: WidgetId,
    on_change: Option<ValueCallback>,
    value_bind: Option<Bind<f64>>,
    strings: &'static UiStrings,
}

impl std::fmt::Debug for Md3NumberField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3NumberField")
            .field("label", &self.field.label())
            .field("value", &self.value)
            .field("min", &self.min)
            .field("max", &self.max)
            .field("step", &self.step)
            .field("text", &self.field.value())
            .finish_non_exhaustive()
    }
}

impl Md3NumberField {
    /// Field without limits, step 1, machine format (`1234.5`).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>, value: impl Into<Prop<f64>>) -> Self {
        let (value, value_bind) = value.into().into_parts();
        let field = Md3TextField::new(label);
        let value_bind = Self::marking(&field, value_bind);
        let mut field = Self {
            field,
            value: if value.is_finite() { value } else { 0.0 },
            min: f64::NEG_INFINITY,
            max: f64::INFINITY,
            step: 1.0,
            format: NumberFormat::new(),
            bare: NumberFormat::new(),
            buttons: true,
            leading_icon: None,
            increment_id: WidgetId::next(),
            decrement_id: WidgetId::next(),
            on_change: None,
            value_bind,
            strings: UiStrings::of(Locale::default()),
        };
        field.apply_buttons();
        field.apply_format();
        field
    }

    /// Range `[min, max]` (either may be infinite). Clamps the initial value
    /// (builders never round it to the step: only commits do).
    pub fn with_range(mut self, min: f64, max: f64) -> Self {
        let (min, max) = if min.is_nan() || max.is_nan() {
            (f64::NEG_INFINITY, f64::INFINITY)
        } else if min <= max {
            (min, max)
        } else {
            (max, min)
        };
        self.min = min;
        self.max = max;
        self.value = self.value.clamp(min, max);
        self.reformat();
        self
    }

    /// Step of the arrows and buttons; committed values round to it.
    /// Non-finite or non-positive steps are ignored.
    pub fn with_step(mut self, step: f64) -> Self {
        if step.is_finite() && step > 0.0 {
            self.step = step;
            self.reformat();
        }
        self
    }

    /// Local format: separators, digits, prefix/suffix (currency, percent).
    pub fn with_format(mut self, format: NumberFormat) -> Self {
        self.format = format;
        self.apply_format();
        self
    }

    /// Extra prefix shown before the value (replaces the format's prefix).
    pub fn with_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.field.set_prefix(prefix.into());
        self
    }

    /// Extra suffix shown after the value (replaces the format's suffix).
    pub fn with_suffix(mut self, suffix: impl Into<String>) -> Self {
        self.field.set_suffix(suffix.into());
        self
    }

    /// Shows the − and + buttons (default `true`).
    pub fn with_buttons(mut self, buttons: bool) -> Self {
        self.buttons = buttons;
        self.apply_buttons();
        self
    }

    /// 24 dp icon at the start of the field. The − button sits in that
    /// place, so the icon shows only with the buttons off
    /// ([`with_buttons(false)`](Self::with_buttons)).
    pub fn with_leading_icon(mut self, icon: &'static str) -> Self {
        self.leading_icon = Some(icon);
        self.apply_buttons();
        self
    }

    /// Container style of the inner text field.
    pub fn with_variant(mut self, variant: TextFieldVariant) -> Self {
        self.field.set_variant(variant);
        self
    }

    /// Explicit changes over the theme's slot of the inner text field
    /// (`TextField` or `TextFieldFilled`), its interaction states included.
    pub fn style(&self) -> &crate::widget_kit::style::StyleOverride {
        self.field.style()
    }

    /// Per-instance style of the inner text field: what it sets replaces the
    /// theme's value for this field only.
    #[must_use]
    pub fn with_style(mut self, style: crate::widget_kit::style::StyleOverride) -> Self {
        self.field.set_style(style);
        self
    }

    /// Changes the per-instance style of the inner text field and repaints,
    /// only if it changed.
    pub fn set_style(&mut self, style: crate::widget_kit::style::StyleOverride) {
        self.field.set_style(style);
    }

    crate::field_status_builders!(delegate | this | this.field);
    // The validators judge the text as typed (formatted, before parsing).
    crate::field_status_builders!(validators delegate | this | this.field);
    crate::text_input_builders!(delegate | this | this.field);
    crate::interaction_event_builders!(delegate | this | this.field);
    // The initial focus is the field's (`delegate_widget!` forwards its
    // `autofocus_target`).
    crate::autofocus!(builders delegate |this| this.field);

    /// Initial value, or a value source (a reactive signal replaces the
    /// value). No `on_change`; the value is adjusted to the limits and the step.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_value(mut self, value: impl Into<Prop<f64>>) -> Self {
        let (value, bind) = value.into().into_parts();
        self.value_bind = Self::marking(&self.field, bind);
        if value.is_finite() {
            self.value = self.snap(value);
        }
        self.reformat();
        self
    }

    /// Disabled field.
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.field.set_disabled(disabled);
        self
    }

    /// Called with each value committed by the user that changed the value.
    pub fn with_on_change(mut self, callback: impl Fn(f64) + 'static) -> Self {
        self.on_change = Some(std::rc::Rc::new(callback));
        self
    }

    /// Committed value.
    pub fn value(&self) -> f64 {
        self.value
    }
    /// Current text in the field (without the format's prefix/suffix).
    pub fn text(&self) -> &str {
        self.field.value()
    }
    /// Minimum and maximum.
    pub fn range(&self) -> (f64, f64) {
        (self.min, self.max)
    }
    /// Step.
    pub fn step(&self) -> f64 {
        self.step
    }
    /// The format.
    pub fn format(&self) -> &NumberFormat {
        &self.format
    }
    /// The inner text field.
    pub fn field(&self) -> &Md3TextField {
        &self.field
    }
    /// Value text with the format's prefix and suffix (the accessible text).
    pub fn value_text(&self) -> String {
        self.format.format(self.value)
    }
    /// Id of the virtual "increase" button.
    pub fn increment_id(&self) -> WidgetId {
        self.increment_id
    }
    /// Id of the virtual "decrease" button.
    pub fn decrement_id(&self) -> WidgetId {
        self.decrement_id
    }
    /// 48 dp target of the − button.
    pub fn decrement_rect(&self, rect: LayoutRect) -> LayoutRect {
        let body = self.field.body_rect(rect);
        LayoutRect::new(body.x, body.y + (body.height - 48.0) * 0.5, 48.0, 48.0)
    }
    /// 48 dp target of the + button.
    pub fn increment_rect(&self, rect: LayoutRect) -> LayoutRect {
        self.field.trailing_rect(rect)
    }

    /// Compact editor of a grid cell: one line, no buttons, starting
    /// with `text` (which may be empty).
    #[cfg(feature = "components-data")]
    pub fn as_cell_editor(&mut self, text: &str) {
        let before = self.field.retained_keys();
        self.buttons = false;
        self.apply_buttons();
        self.field.set_inline(true);
        self.field.set_value(text.to_string());
        self.field
            .set_cursor_pos(iron_engine_core::text::grapheme_count(text));
        self.field.mark_changes(before);
    }

    /// Sets the value from code: snapped, reformatted, no `on_change`.
    pub fn set_value(&mut self, value: f64) {
        let before = self.field.retained_keys();
        if value.is_finite() {
            self.value = self.snap(value);
        }
        self.reformat();
        self.field.mark_changes(before);
    }

    /// One step up (`steps` > 0) or down, as the arrows do (a user commit).
    pub fn step_by(&mut self, steps: f64) -> bool {
        if self.field.is_disabled() || self.field.is_readonly() {
            return false;
        }
        let before = self.field.retained_keys();
        let base = self.parsed().unwrap_or(self.value);
        let base = self.snap(base);
        let changed = self.commit(base + steps * self.step);
        self.field.mark_changes(before);
        changed
    }

    /// A bound value marks the inner field (whose marks this field
    /// shares) when its source changes, so the containers above, which
    /// remember a clean or idle subtree until something is marked, ask again.
    fn marking(field: &Md3TextField, bind: Option<Bind<f64>>) -> Option<Bind<f64>> {
        match (bind, field.dirty_flags()) {
            (Some(bind), Some(flags)) => {
                Some(bind.marking(flags.clone(), Dirty::LAYOUT | Dirty::PAINT))
            }
            (bind, _) => bind,
        }
    }

    /// A value from the bound source waits to be applied.
    fn bind_pending(&self) -> bool {
        self.value_bind.as_ref().is_some_and(Bind::has_pending)
    }

    fn apply_buttons(&mut self) {
        if self.buttons {
            self.field.set_leading_icon(Some(ICON_REMOVE));
            self.field.set_trailing_action(Some(TrailingAction::Icon {
                icon: md3_icons::Md3IconPaths::ADD,
                label: self.strings.increase.to_owned(),
            }));
        } else {
            self.field.set_leading_icon(self.leading_icon);
            self.field.set_trailing_action(None);
        }
    }

    fn apply_format(&mut self) {
        self.bare = self.format.clone().with_prefix("").with_suffix("");
        self.field.set_prefix(self.format.prefix.trim().to_owned());
        self.field.set_suffix(self.format.suffix.trim().to_owned());
        let filter = InputFilter::number(self.format.clone());
        self.field =
            std::mem::replace(&mut self.field, Md3TextField::new("")).with_input_filter(filter);
        self.reformat();
    }

    /// Writes the formatted value into the field (no edit history entry for
    /// the user, no `on_change` of the text field).
    fn reformat(&mut self) {
        let text = self.bare.format(self.value);
        if self.field.value() != text {
            self.field
                .set_cursor_pos(iron_engine_core::text::grapheme_count(&text));
            self.field.set_selection_anchor(None);
            self.field.set_value(text);
        }
        self.field.set_validation_error(None);
    }

    fn parsed(&self) -> Option<f64> {
        let text = self.field.value().trim();
        self.format
            .parse(text)
            .or_else(|| self.bare.parse(text))
            .filter(|v| v.is_finite())
    }

    /// Rounds to the step (from the minimum when finite) and clamps.
    fn snap(&self, value: f64) -> f64 {
        let origin = if self.min.is_finite() { self.min } else { 0.0 };
        let steps = ((value - origin) / self.step).round();
        let mut snapped = origin + steps * self.step;
        // Removes binary noise: keep the step's decimal places.
        let decimals = decimals_of(self.step).max(decimals_of(origin));
        let scale = 10f64.powi(decimals);
        snapped = (snapped * scale).round() / scale;
        if snapped > self.max {
            snapped = self.max;
        }
        if snapped < self.min {
            snapped = self.min;
        }
        if snapped == 0.0 {
            0.0
        } else {
            snapped
        }
    }

    /// Commits a user value: snap, reformat, write the bind, `on_change`.
    fn commit(&mut self, value: f64) -> bool {
        let next = self.snap(value);
        let changed = next != self.value;
        self.value = next;
        self.reformat();
        if changed {
            if let Some(bind) = &self.value_bind {
                bind.write(next);
            }
            if let Some(callback) = &self.on_change {
                callback(next);
            }
        }
        changed
    }

    /// Commits the typed text (blur, Enter). Empty text restores the value;
    /// unparseable text stays, marked invalid.
    fn commit_text(&mut self) -> bool {
        if self.field.value().trim().is_empty() {
            self.reformat();
            return false;
        }
        match self.parsed() {
            Some(v) => self.commit(v),
            None => {
                self.field
                    .set_validation_error(Some(self.strings.cell_invalid_number.to_owned()));
                false
            }
        }
    }

    fn revalidate_text(&mut self) {
        let text = self.field.value().trim();
        let invalid = self.strings.cell_invalid_number;
        let error = (!text.is_empty() && self.parsed().is_none()).then(|| invalid.to_owned());
        self.field.set_validation_error(error);
    }

    fn sync_props(&mut self) -> bool {
        if let Some(value) = self.value_bind.as_ref().and_then(Bind::take) {
            if value.is_finite() {
                let next = self.snap(value);
                if next != self.value() || self.field.value() != self.bare.format(next) {
                    self.value = next;
                    self.reformat();
                    return true;
                }
            }
        }
        false
    }

    /// A step asked by the user (arrow keys, the − and + buttons, assistive
    /// technology): announces the new value, or the end it was already at.
    fn user_step(&mut self, steps: f64) -> bool {
        let at_limit = if steps > 0.0 {
            self.at_max()
        } else {
            self.at_min()
        };
        let changed = self.step_by(steps);
        crate::widget_kit::feedback::stepped(changed, at_limit);
        changed
    }

    /// A value the user jumped to (Home, End).
    fn user_commit(&mut self, value: f64) -> bool {
        let changed = self.commit(value);
        crate::widget_kit::feedback::stepped(changed, true);
        changed
    }

    /// Decimal places a committed value can have: the step's, counted from
    /// the minimum when it is finite (the same rule as the snapping).
    fn decimals(&self) -> u32 {
        let origin = if self.min.is_finite() { self.min } else { 0.0 };
        decimals_of(self.step).max(decimals_of(origin)).max(0) as u32
    }

    fn at_min(&self) -> bool {
        self.value <= self.min
    }
    fn at_max(&self) -> bool {
        self.value >= self.max
    }
}

/// Decimal places of a step (0..=12).
fn decimals_of(value: f64) -> i32 {
    let mut d = 0;
    while d < 12 {
        let scaled = value * 10f64.powi(d);
        if (scaled - scaled.round()).abs() < 1e-9 * scaled.abs().max(1.0) {
            break;
        }
        d += 1;
    }
    d
}

impl Widget for Md3NumberField {
    iron_engine_core::delegate_widget! {
        field;
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            let before = self.field.retained_keys();
            let strings = ctx.strings();
            if !std::ptr::eq(self.strings, strings) {
                self.strings = strings;
                self.apply_buttons();
                // The label of the + button.
                self.field.mark_dirty(Dirty::PAINT);
            }
            self.sync_props();
            self.field.mark_changes(before);
            self.field.laid_out(engine, ctx)
        }

        fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
            Bind::wake(self.value_bind.as_ref(), &wake);
            self.field.set_wakeup_notifier(wake);
        }

        // The number or the decimal keyboard, by the step.
        fn text_input_traits(
            &self,
        ) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
            let keyboard = crate::widget_kit::text_input::number_keyboard(self.decimals());
            self.field
                .text_input_traits_with(|traits| traits.with_keyboard(keyboard))
        }

        fn retained_layout(&self) -> bool {
            true
        }

        fn layout_clean(&self) -> bool {
            !self.bind_pending() && self.field.layout_clean()
        }

        fn tick_idle(&self) -> bool {
            !self.bind_pending() && self.field.tick_idle()
        }

        fn tick(&mut self, dt: f32) -> bool {
            let before = self.field.retained_keys();
            let props = self.sync_props();
            let moving = self.field.tick(dt) | props;
            self.field.mark_changes(before);
            moving
        }

        fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
            let before = self.field.retained_keys();
            let response = self.handle_event_inner(event, rect);
            self.field.mark_changes(before);
            response
        }

        fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
            let mut node = self.field.accessibility_node(rect)?;
            node.role = AccessibilityRole::SpinButton;
            // An unbounded side stays infinite, and the bridges
            // publish no bound for it (it was ±f64::MAX, announced as a
            // huge number).
            node = node.with_range(
                AccessibleRange::new(self.value, self.min, self.max).with_step(self.step),
            );
            node.value = Some(if self.is_invalid() {
                self.field.value().to_owned()
            } else {
                self.value_text()
            });
            Some(node)
        }

        fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
            if !self.buttons {
                return Vec::new();
            }
            let disabled = self.field.is_disabled();
            vec![
                AccessibleNode::new(
                    self.decrement_id,
                    AccessibilityRole::Button,
                    self.decrement_rect(rect),
                )
                .with_label(self.strings.decrease.to_owned())
                .with_disabled(disabled || self.at_min()),
                AccessibleNode::new(
                    self.increment_id,
                    AccessibilityRole::Button,
                    self.increment_rect(rect),
                )
                .with_label(self.strings.increase.to_owned())
                .with_disabled(disabled || self.at_max()),
            ]
        }
    }
}

impl Md3NumberField {
    /// Event handling (see `Widget::handle_event`).
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let disabled = self.field.is_disabled();
        let readonly = self.field.is_readonly();
        if !disabled && !readonly {
            match &event.kind {
                DomEventKind::AccessibilityItem { target, activate } if *activate => {
                    if *target == self.increment_id {
                        self.user_step(1.0);
                        return EventResponse::Consumed;
                    }
                    if *target == self.decrement_id {
                        self.user_step(-1.0);
                        return EventResponse::Consumed;
                    }
                }
                DomEventKind::AccessibilitySetValue(text) => {
                    let value = self
                        .format
                        .parse(text)
                        .or_else(|| self.bare.parse(text))
                        .or_else(|| text.trim().parse::<f64>().ok())
                        .filter(|v| v.is_finite());
                    return match value {
                        Some(v) => {
                            self.commit(v);
                            EventResponse::Consumed
                        }
                        None => EventResponse::Ignored,
                    };
                }
                DomEventKind::Click | DomEventKind::PointerDown { .. } if self.buttons => {
                    let (x, y) = (event.client_x, event.client_y);
                    let up = self.increment_rect(rect).contains_point(x, y);
                    let down = !up && self.decrement_rect(rect).contains_point(x, y);
                    if up || down {
                        if !self.field.is_focused() {
                            self.field
                                .handle_event(&DomEvent::new(DomEventKind::Focus), rect);
                        }
                        if matches!(event.kind, DomEventKind::Click) {
                            self.user_step(if up { 1.0 } else { -1.0 });
                        }
                        return EventResponse::Consumed;
                    }
                }
                DomEventKind::KeyDown {
                    ctrl: false,
                    alt: false,
                    ..
                } if self.field.is_focused() => {
                    let handled = match key_code(event) {
                        Some(KEY_UP) => Some(self.user_step(1.0)),
                        Some(KEY_DOWN) => Some(self.user_step(-1.0)),
                        Some(KEY_PAGE_UP) => Some(self.user_step(10.0)),
                        Some(KEY_PAGE_DOWN) => Some(self.user_step(-10.0)),
                        Some(KEY_HOME) if self.min.is_finite() => Some(self.user_commit(self.min)),
                        Some(KEY_END) if self.max.is_finite() => Some(self.user_commit(self.max)),
                        Some(KEY_ENTER) => {
                            let was_invalid = self.field.validation_error().is_some();
                            let changed = self.commit_text();
                            // Enter is the field's submit: its validators run.
                            use crate::widget_kit::field_validation::ValidatedField as _;
                            self.field.run_validation(
                                crate::widget_kit::field_validation::ValidationTrigger::Submit,
                            );
                            crate::widget_kit::feedback::validated(
                                was_invalid,
                                self.field.validation_error().is_some(),
                            );
                            Some(changed)
                        }
                        _ => None,
                    };
                    if handled.is_some() {
                        return EventResponse::Consumed;
                    }
                }
                _ => {}
            }
        }
        let was_focused = self.field.is_focused();
        // A hash of the text, not a copy of it per event.
        let before = iron_engine_core::layout::layout_key(&self.field.value());
        let response = self.field.handle_event(event, rect);
        if was_focused && !self.field.is_focused() && !disabled {
            // Blur (or a click outside): commit and round to the step.
            let was_invalid = self.field.validation_error().is_some();
            self.commit_text();
            crate::widget_kit::feedback::validated(
                was_invalid,
                self.field.validation_error().is_some(),
            );
        } else if iron_engine_core::layout::layout_key(&self.field.value()) != before {
            self.revalidate_text();
        }
        response
    }
}
