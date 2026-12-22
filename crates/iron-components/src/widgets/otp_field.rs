//! # OTP field
//!
//! [`Md3OtpField`]: a verification code word in boxes. A single
//! focusable widget (one Tab stop) with one virtual node per box, labeled
//! "Digit n of N"; `active_descendant` points to the focused box.

use iron_engine_core::core::keyboard::vk;
use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::layout::TextLayout;

use super::expressive_support::{
    key_code, shape, KEY_BACKSPACE, KEY_DELETE, KEY_END, KEY_HOME, KEY_LEFT, KEY_RIGHT,
};

/// V key (Ctrl+V) in the core key code.
const KEY_V: u32 = vk::V;
/// Character shown in place of the digit with `with_mask`.
const MASK_CHAR: &str = "•";

type TextCallback = iron_controls::widget_kit::callback::Callback<dyn Fn(&str)>;

/// MD3 OTP field (verification code).
///
/// - Each box holds one character: a digit (default) or a letter/digit with
///   `with_integer_only(false)`. Typing fills the current box and advances.
/// - Backspace clears the current box; on an empty box it moves back one and clears the
///   previous one. Delete clears the current one. Arrows and Home/End move focus.
/// - Pasting (Ctrl+V or text at once) distributes the characters starting at the
///   first box and replaces the whole code; characters that do not fit
///   are discarded, as are invalid ones.
/// - [`with_mask`](Self::with_mask) shows `•` instead of the digits (the accessible text
///   too).
/// - [`with_on_change`](Self::with_on_change) fires on every change by the
///   user; [`with_on_complete`](Self::with_on_complete) fires when a
///   change leaves all boxes filled.
///
/// ```
/// use iron_components::widgets::Md3OtpField;
/// let otp = Md3OtpField::new(6).with_mask(true);
/// assert_eq!(otp.value(), "");
/// assert!(!otp.is_complete());
/// ```
pub struct Md3OtpField {
    id: WidgetId,
    cell_ids: Vec<WidgetId>,
    cells: Vec<Option<char>>,
    focus: usize,
    focused: bool,
    /// The box under the pointer.
    hover: Option<usize>,
    /// The pointer is over the field (reported to the app).
    hovered: bool,
    /// The interaction events reported to the app (hover and focus).
    interaction: iron_controls::widget_kit::interaction_events::InteractionEvents,
    /// What the app set over the derived text-input traits.
    input_traits: iron_controls::widget_kit::text_input::TextInputOverrides,
    /// Explicit changes over the theme's `TextField` slot, which the boxes
    /// follow.
    style: iron_controls::widget_kit::style::StyleOverride,
    /// Change between the styles of two interaction states, per box.
    fade: iron_controls::widget_kit::state_fade::ItemFade<usize>,
    mask: bool,
    integer_only: bool,
    /// `None` uses the localized default group name.
    label: Option<String>,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<Bind<String>>,
    strings: &'static UiStrings,
    metrics: UiMetrics,
    on_change: TextCallback,
    on_complete: TextCallback,
    /// Marks for the tick scheduler (see `tick_idle`) and
    /// the retained layout (see `layout_clean`).
    marks: Retained,
    /// Disabled: ignores pointer, keyboard and text.
    disabled: bool,
    disabled_bind: Option<Bind<bool>>,
    value_bind: Option<Bind<String>>,
    /// The error, the required flag and the supporting text (a line under
    /// the boxes).
    status: iron_controls::widget_kit::field_status::FieldStatus,
    /// The app's validators of the code and their runs.
    validation: iron_controls::widget_kit::field_validation::FieldValidation,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)).
    autofocus: iron_controls::widget_kit::autofocus::Autofocus,
    /// Brute-force protection (`with_attempt_policy`).
    #[cfg(feature = "security")]
    attempt: Option<crate::security::AttemptBinding>,
}

impl std::fmt::Debug for Md3OtpField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3OtpField")
            .field("length", &self.cells.len())
            .field("value", &self.value())
            .field("focus", &self.focus)
            .field("mask", &self.mask)
            .field("integer_only", &self.integer_only)
            .finish_non_exhaustive()
    }
}

impl Md3OtpField {
    /// Field with `length` boxes (minimum 1), digits only, no mask.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(length: usize) -> Self {
        let length = length.max(1);
        Self {
            id: WidgetId::next(),
            cell_ids: (0..length).map(|_| WidgetId::next()).collect(),
            cells: vec![None; length],
            focus: 0,
            focused: false,
            hover: None,
            hovered: false,
            interaction: iron_controls::widget_kit::interaction_events::InteractionEvents::NONE,
            input_traits: iron_controls::widget_kit::text_input::TextInputOverrides::NONE,
            style: iron_controls::widget_kit::style::StyleOverride::NONE,
            fade: Default::default(),
            mask: false,
            integer_only: true,
            label: None,
            label_bind: None,
            strings: UiStrings::of(Locale::default()),
            metrics: UiMetrics::default(),
            on_change: TextCallback::none(),
            on_complete: TextCallback::none(),
            marks: Retained::new(),
            disabled: false,
            disabled_bind: None,
            value_bind: None,
            status: iron_controls::widget_kit::field_status::FieldStatus::new(),
            validation: iron_controls::widget_kit::field_validation::FieldValidation::new(),
            autofocus: iron_controls::widget_kit::autofocus::Autofocus::NONE,
            #[cfg(feature = "security")]
            attempt: None,
        }
    }

    with_id_builder!();
    iron_controls::autofocus!(builders field autofocus);
    iron_controls::style_override_builders!(marks);
    iron_controls::field_status_builders!(field status, retained marks);
    // The validators judge the code: the characters typed, in order. A code
    // that becomes complete runs them at once, as a submit does.
    iron_controls::field_status_builders!(
        validators field validation, flags |this| this.marks.handle()
    );
    iron_controls::text_input_builders!(field input_traits);
    iron_controls::interaction_event_builders!(field interaction, hover_focus);

    /// The boxes' area: `rect` without the line of the error or supporting
    /// text under them.
    fn body_rect(&self, rect: LayoutRect) -> LayoutRect {
        if self.status.is_empty() && !self.validation.has_async() {
            return rect;
        }
        let row = self.row_height(rect.width);
        LayoutRect::new(rect.x, rect.y, rect.width, (rect.height - row).max(0.0))
    }

    /// Height of the line under the boxes: the error or supporting text,
    /// and at least one line while an asynchronous validator is set (its
    /// spinner shows at the end of that line).
    fn row_height(&self, width: f32) -> f32 {
        let row = self.status.row_height(self.metrics, width);
        if self.validation.has_async() {
            row.max(self.metrics.text_height(20.0))
        } else {
            row
        }
    }

    /// The spinner of an asynchronous validator: 16 dp at the end of the
    /// line under the boxes.
    fn spinner_slot(&self, rect: LayoutRect) -> LayoutRect {
        let body = self.body_rect(rect);
        let row = (rect.height - body.height).max(0.0);
        LayoutRect::new(
            rect.x + rect.width - 16.0,
            body.y + body.height + (row - 16.0) * 0.5,
            16.0,
            16.0,
        )
    }

    /// The code's validation at the moment `trigger`: the required check,
    /// then the app's validators over the code.
    fn validate(
        &mut self,
        trigger: iron_controls::widget_kit::field_validation::ValidationTrigger,
    ) {
        self.check_required();
        if !self.validation.is_set() {
            return;
        }
        let mut code = self.value();
        let changed = self.validation.check(&code, trigger, &mut self.status);
        iron_controls::inputs::zeroize_string(&mut code);
        if changed {
            self.marks.mark(
                iron_controls::widget_kit::field_status::STATUS_DIRTY
                    .union(iron_controls::widget_kit::field_validation::VALIDATION_DIRTY),
            );
        }
    }

    /// The required check: a required code left empty gets the localized
    /// error; a typed one has it cleared.
    fn check_required(&mut self) {
        let filled = self.cells.iter().any(Option::is_some);
        if self.status.check_required(filled, self.strings) {
            self.marks
                .mark(iron_controls::widget_kit::field_status::STATUS_DIRTY);
        }
    }

    /// The interaction state of the box `index`: hovered, focused (the box
    /// the keyboard types into) and disabled.
    fn cell_state(&self, index: usize) -> md3_design::app_style::InteractionState {
        let live = !self.disabled;
        self.status.state(
            md3_design::app_style::InteractionState::REST
                .hovered(live && self.hover == Some(index))
                .focused(live && self.focused && index == self.focus)
                .disabled(self.disabled),
        )
    }

    /// The box whose style fades: the one under the pointer, else the one
    /// with the keyboard.
    fn hot_cell(&self) -> Option<(usize, md3_design::app_style::InteractionState)> {
        if self.disabled {
            return None;
        }
        let index = self.hover.or(self.focused.then_some(self.focus))?;
        Some((index, self.cell_state(index)))
    }

    /// What the box `index` paints: its own look, with the theme's and the
    /// instance's `TextField` style and the style of its state over it.
    fn cell_look(
        &self,
        theme: &ThemeManager,
        index: usize,
        height: f32,
    ) -> iron_controls::widget_kit::style::OwnLook {
        use md3_design::app_style::StyleSlot;
        let s = theme.scheme();
        let active = self.focused && index == self.focus;
        // style-variant: the boxes of a code field are filled, whatever the text field variant
        let fill = s.surface_container_highest;
        let mut look = iron_controls::widget_kit::style::OwnLook::flat(
            fill,
            [theme.tokens().shape.large; 4],
            s.on_surface,
        );
        look.border = active.then_some((s.primary, self.metrics.components().otp.active_outline));
        if self.status.is_invalid() && !self.disabled {
            // An invalid code outlines every box in the error color.
            look.border = Some((
                s.error,
                if active {
                    self.metrics.components().otp.active_outline
                } else {
                    1.0
                },
            ));
        }
        let mix = self.fade.mix(
            theme,
            StyleSlot::TextField,
            &self.style,
            height,
            index,
            || self.cell_state(index),
        );
        look.styled(
            theme,
            StyleSlot::TextField,
            &self.style,
            iron_controls::widget_kit::style::VariantMode::of(self.disabled, false),
            height,
            &mix,
        )
    }

    /// Initial code, or a code source (a reactive signal replaces the
    /// boxes). Invalid characters are dropped; no callbacks.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_value(mut self, value: impl Into<Prop<String>>) -> Self {
        let (value, bind) = value.into().into_parts();
        self.value_bind = bind.map(|b| b.marking(self.marks.handle(), Dirty::PAINT | Dirty::TICK));
        self.set_code(&value);
        self
    }

    /// Disabled field: receives no pointer, keyboard or text. Accepts a fixed
    /// value or a reactive signal.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_disabled(mut self, disabled: impl Into<Prop<bool>>) -> Self {
        let (disabled, bind) = disabled.into().into_parts();
        self.disabled = disabled;
        self.disabled_bind =
            bind.map(|b| b.marking(self.marks.handle(), Dirty::PAINT | Dirty::TICK));
        self.marks.flags().mark(Dirty::PAINT);
        self
    }

    /// Inverse of [`with_disabled`](Self::with_disabled); accepts the same sources.
    pub fn with_enabled(self, enabled: impl Into<Prop<bool>>) -> Self {
        self.with_disabled(enabled.into().negate())
    }

    /// Disabled field.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Shows `•` in each filled box (the accessible text too).
    pub fn with_mask(mut self, mask: bool) -> Self {
        self.mask = mask;
        self.marks.flags().mark(Dirty::PAINT);
        self
    }

    /// Digits only (default `true`). With `false`, accepts letters and digits.
    pub fn with_integer_only(mut self, integer_only: bool) -> Self {
        self.integer_only = integer_only;
        self
    }

    /// Group name for assistive technology: a fixed text or a signal the
    /// field follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = Some(label);
        self.label_bind = bind.map(|b| b.marking(self.marks.handle(), Dirty::PAINT));
        self
    }

    /// Called on every change made by the user, with the current code.
    pub fn with_on_change(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_change.set(std::rc::Rc::new(callback));
        self
    }

    /// Called when a change leaves all boxes filled, with the
    /// complete code. Does not fire without a change.
    pub fn with_on_complete(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_complete.set(std::rc::Rc::new(callback));
        self
    }

    /// Current code: the filled characters, in order. Empty boxes in the
    /// middle are omitted.
    pub fn value(&self) -> String {
        self.cells.iter().flatten().collect()
    }

    /// Number of boxes.
    pub fn length(&self) -> usize {
        self.cells.len()
    }

    /// All boxes filled.
    pub fn is_complete(&self) -> bool {
        self.cells.iter().all(Option::is_some)
    }

    /// Index of the focused box.
    pub fn focus_index(&self) -> usize {
        self.focus
    }

    /// Puts `text` into the boxes starting from the first (valid characters only, the
    /// excess is dropped). Does not move focus or call the callbacks.
    fn set_code(&mut self, text: &str) {
        let chars: Vec<char> = text
            .chars()
            .filter(|c| self.accepts(*c))
            .take(self.cells.len())
            .collect();
        for (i, cell) in self.cells.iter_mut().enumerate() {
            *cell = chars.get(i).copied();
        }
        self.marks.flags().mark(Dirty::PAINT);
        // Validators that already ran judge the new code too.
        if self.validation.is_armed() {
            self.validate(iron_controls::widget_kit::field_validation::ValidationTrigger::Value);
        }
    }

    /// Empties all boxes and returns to the first. Does not call the callbacks.
    pub fn clear(&mut self) {
        self.cells.iter_mut().for_each(|c| *c = None);
        self.focus = 0;
        self.marks.flags().mark(Dirty::PAINT);
    }

    /// Id of the virtual node of box `index`.
    pub fn cell_id(&self, index: usize) -> Option<WidgetId> {
        self.cell_ids.get(index).copied()
    }

    /// Rectangle of box `index` within the widget rectangle.
    pub fn cell_rect(&self, rect: LayoutRect, index: usize) -> LayoutRect {
        let rect = self.body_rect(rect);
        let height = self.cell_height();
        let y = rect.y + (rect.height - height).max(0.0) * 0.5;
        LayoutRect::new(
            rect.x
                + index as f32
                    * (self.metrics.components().otp.cell_width
                        + self.metrics.components().otp.cell_gap),
            y,
            self.metrics.components().otp.cell_width,
            height,
        )
    }

    fn cell_height(&self) -> f32 {
        self.metrics
            .text_height(self.metrics.components().otp.cell_height)
    }

    fn accepts(&self, c: char) -> bool {
        if self.integer_only {
            c.is_ascii_digit()
        } else {
            c.is_alphanumeric()
        }
    }

    /// Protects the code with `guard` under `key`. A complete code
    /// calls `verify` (after `on_complete`) only while the key is not
    /// waiting; a wrong code clears the boxes and announces the attempts
    /// left or the lockout, during which typing is refused.
    #[cfg(feature = "security")]
    pub fn with_attempt_policy(
        mut self,
        guard: crate::security::AttemptGuard,
        key: impl Into<String>,
        verify: impl Fn(&str) -> bool + 'static,
    ) -> Self {
        self.attempt = Some(crate::security::AttemptBinding::new(guard, key, verify));
        self
    }

    /// The attempt binding, when the field is protected.
    #[cfg(feature = "security")]
    pub fn attempt_binding(&self) -> Option<&crate::security::AttemptBinding> {
        self.attempt.as_ref()
    }

    /// Verifies a complete code and reacts to the result.
    #[cfg(feature = "security")]
    fn run_attempt(&mut self) {
        let Some(binding) = self.attempt.clone() else {
            return;
        };
        if !self.is_complete() {
            return;
        }
        let mut code = self.value();
        let state = binding.submit(&code);
        crate::widgets::inputs::zeroize_string(&mut code);
        binding.take_changed();
        if let Some(message) = crate::security::AttemptBinding::message(state, self.strings) {
            iron_engine_core::core::accessibility::announce(
                message,
                iron_engine_core::core::accessibility::AccessibleLive::Assertive,
            );
            self.clear();
        }
    }

    /// During a lockout, typing is refused (Tab passes).
    #[cfg(feature = "security")]
    fn attempt_blocks(&self, event: &DomEvent) -> bool {
        let Some(binding) = &self.attempt else {
            return false;
        };
        let typing = match &event.kind {
            DomEventKind::KeyDown { key_code, .. } => *key_code != vk::Tab,
            DomEventKind::TextInput(_) | DomEventKind::ImePreedit(..) => true,
            _ => false,
        };
        typing && binding.blocked().is_some_and(|w| w.lockout)
    }

    /// User-made change: calls `on_change` and, if it filled everything,
    /// `on_complete`. Nothing happens without a change.
    fn notify(&self, before: &str) {
        let after = self.value();
        if after == before {
            return;
        }
        self.on_change.call(after.as_str());
        if self.is_complete() {
            self.on_complete.call(after.as_str());
        }
    }

    /// Types a character into the focused box and advances.
    fn type_char(&mut self, c: char) -> EventResponse {
        if !self.accepts(c) {
            return EventResponse::Ignored;
        }
        let before = self.value();
        if let Some(cell) = self.cells.get_mut(self.focus) {
            *cell = Some(c);
        }
        if self.focus + 1 < self.cells.len() {
            self.focus += 1;
        }
        self.notify(&before);
        EventResponse::Consumed
    }

    /// Distributes `text` across the boxes starting from the first, replacing the
    /// whole code. Only valid characters go in.
    fn distribute(&mut self, text: &str) -> EventResponse {
        let chars: Vec<char> = text
            .chars()
            .filter(|c| self.accepts(*c))
            .take(self.cells.len())
            .collect();
        if chars.is_empty() {
            return EventResponse::Ignored;
        }
        let before = self.value();
        for (i, cell) in self.cells.iter_mut().enumerate() {
            *cell = chars.get(i).copied();
        }
        self.focus = (chars.len() - 1).min(self.cells.len() - 1);
        self.notify(&before);
        EventResponse::Consumed
    }

    /// Backspace: clears the current box; on an empty box it moves back and clears the
    /// previous one.
    fn backspace(&mut self) -> EventResponse {
        let before = self.value();
        if !matches!(self.cells.get(self.focus), Some(Some(_))) {
            if self.focus == 0 {
                return EventResponse::Consumed;
            }
            self.focus -= 1;
        }
        if let Some(cell) = self.cells.get_mut(self.focus) {
            *cell = None;
        }
        self.notify(&before);
        EventResponse::Consumed
    }

    /// Delete: clears the current box and stays on it.
    fn delete(&mut self) -> EventResponse {
        let before = self.value();
        if let Some(cell) = self.cells.get_mut(self.focus) {
            *cell = None;
        }
        self.notify(&before);
        EventResponse::Consumed
    }

    fn move_focus(&mut self, index: usize) -> EventResponse {
        self.focus = index.min(self.cells.len() - 1);
        EventResponse::Consumed
    }

    fn cell_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        (0..self.cells.len()).find(|&i| self.cell_rect(rect, i).contains_point(x, y))
    }

    /// Accessible text of a box: the character, or `•` with a mask.
    fn cell_value(&self, index: usize) -> String {
        match self.cells.get(index).copied().flatten() {
            Some(_) if self.mask => MASK_CHAR.to_owned(),
            Some(c) => c.to_string(),
            None => String::new(),
        }
    }
}

impl Widget for Md3OtpField {
    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::Own
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    iron_controls::autofocus!(widget field autofocus);

    fn is_focusable(&self) -> bool {
        true
    }

    /// The box being typed, so the system keyboard opens for the code.
    fn ime_caret_area(&self, rect: LayoutRect) -> Option<LayoutRect> {
        (self.focused && !self.disabled).then(|| self.cell_rect(rect, self.focus))
    }

    /// A one-time code: the number keyboard for digits, capitals for a code
    /// with letters, the code received by message offered by the system; a
    /// masked code is secret.
    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        use iron_engine_core::core::text_input::{
            AutofillHint, Capitalization, KeyboardKind, TextInputTraits,
        };
        if !self.focused || self.disabled {
            return None;
        }
        let derived = TextInputTraits::new()
            .with_autofill(AutofillHint::OneTimeCode)
            .with_secret(self.mask);
        let derived = if self.integer_only {
            derived.with_keyboard(KeyboardKind::Number)
        } else {
            derived.with_capitalization(Capitalization::Characters)
        };
        Some(self.input_traits.apply(derived))
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.autofocus.on_layout(self.id, !self.disabled);
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        self.validation.set_context(self.strings, &ctx.motion);
        self.status.sync();
        let count = self.cells.len() as f32;
        let width = count * self.metrics.components().otp.cell_width
            + (count - 1.0) * self.metrics.components().otp.cell_gap;
        let height = self.cell_height() + self.row_height(width);
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Dp(width))
            .with_height(CssValue::Dp(height));
        style.min_height = CssValue::Dp(height);
        style.flex_shrink = 0.0;
        if self.fade.sync(
            md3_design::app_style::StyleSlot::TextField,
            &self.style,
            ctx,
        ) {
            self.marks.mark(Dirty::PAINT);
        }
        // The boxes' size is the whole layout (the metrics are in
        // the context the record compares).
        if let Some(node) = self.marks.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.marks.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        for i in 0..self.cells.len() {
            let cell = self.cell_rect(rect, i);
            let look = self.cell_look(theme, i, cell.height);
            let (border, width) = look.border.unwrap_or((s.primary.with_alpha(0), 0.0));
            instances.push(shape(cell, clip, look.radii, look.fill, border, width));
        }
        // The spinner of an asynchronous validator that waits.
        if self.validation.is_validating() {
            self.validation
                .paint(self.spinner_slot(rect), s.primary, clip, instances);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        if !self.status.is_empty() {
            let body = self.body_rect(rect);
            self.status.paint_row(
                self.metrics,
                rect,
                body.y + body.height,
                clip,
                theme,
                self.disabled,
                false,
                text_commands,
            );
        }
        let style = self.metrics.type_style(TypeRole::TitleLarge);
        for (i, cell_char) in self.cells.iter().enumerate() {
            if cell_char.is_none() {
                continue;
            }
            let text = self.cell_value(i);
            let cell = self.cell_rect(rect, i);
            let color = self
                .cell_look(theme, i, cell.height)
                .content
                .to_linear_f32_rgba();
            let width = TextLayout::shape_styled(&text, &style).width;
            let x = cell.x + (cell.width - width) * 0.5;
            let baseline = style.centered_baseline(cell.y, cell.height);
            text_commands.push(TextDrawCommand::styled(
                text,
                x,
                baseline,
                &style,
                color,
                clip.to_array(),
            ));
        }
    }

    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.marks.flags())
    }

    /// Retained layout. The layout reads only the number of boxes
    /// (fixed at construction) and the context; every change of what is
    /// painted marks (events, `clear`, the binds).
    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.marks.is_clean()
    }

    /// Nothing animates: `tick` only has work when a bound source changed
    /// (the binds mark the field). Every state change still marks (`clear`,
    /// `handle_event`), per the contract.
    fn tick_idle(&self) -> bool {
        !self.marks.flags().needs_tick()
            && self.validation.is_idle()
            && !self.disabled_bind.as_ref().is_some_and(Bind::has_pending)
            && !self.value_bind.as_ref().is_some_and(Bind::has_pending)
    }

    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            self.label = Some(label);
        }
        let mut changed = Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        // A field disabled by its setter or its source reports no hover
        // and no focus.
        self.interaction.tick(self.disabled);
        if self.status.sync() {
            self.marks
                .mark(iron_controls::widget_kit::field_status::STATUS_DIRTY);
            changed = true;
        }
        if let Some(text) = self.value_bind.as_ref().and_then(Bind::take) {
            self.set_code(&text);
            changed = true;
        }
        let hot = if self.fade.is_styled() {
            self.hot_cell()
        } else {
            None
        };
        if self.fade.tick(|| hot, dt) {
            self.marks.mark(Dirty::PAINT);
            changed = true;
        }
        // The asynchronous validator: its delay and its answer.
        let polled = self.validation.poll(&mut self.status);
        if polled.changed {
            self.marks.mark(
                iron_controls::widget_kit::field_status::STATUS_DIRTY
                    .union(iron_controls::widget_kit::field_validation::VALIDATION_DIRTY),
            );
        }
        if self.validation.tick_spinner(dt) {
            self.marks.mark(Dirty::PAINT);
            changed = true;
        }
        changed || polled.changed || polled.waiting
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.fade.set_reduced_motion(reduced);
        self.validation.set_reduced_motion(reduced);
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.disabled_bind.as_ref(), &wake);
        Bind::wake(self.value_bind.as_ref(), &wake);
        Bind::wake(self.label_bind.as_ref(), &wake);
        self.status.set_wake(&wake);
        self.validation.set_wake(&wake);
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let response = self.handle_event_checked(event, rect);
        match event.kind {
            DomEventKind::PointerMove { .. } => {
                self.hovered =
                    !self.disabled && rect.contains_point(event.client_x, event.client_y);
            }
            DomEventKind::PointerLeave | DomEventKind::PointerCancel => self.hovered = false,
            _ => {}
        }
        let state = iron_controls::widget_kit::interaction_events::InteractionSnapshot::new(
            self.hovered,
            false,
            self.focused,
        );
        self.interaction.observe(event, state, self.disabled, None);
        response
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
            .with_label(
                self.label
                    .clone()
                    .unwrap_or_else(|| self.strings.otp_default_label.to_owned()),
            )
            .with_focusable(!self.disabled)
            .with_focused(self.focused)
            .with_disabled(self.disabled);
        node = self.validation.annotate(self.status.annotate(node));
        if self.focused {
            node.active_descendant = self.cell_ids.get(self.focus).copied();
        }
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let count = self.cells.len();
        (0..count)
            .filter_map(|i| {
                let id = *self.cell_ids.get(i)?;
                let mut node =
                    AccessibleNode::new(id, AccessibilityRole::TextField, self.cell_rect(rect, i))
                        .with_label(fill(
                            self.strings.otp_digit_template,
                            &[&(i + 1).to_string(), &count.to_string()],
                        ))
                        .with_focusable(!self.disabled)
                        .with_focused(self.focused && i == self.focus)
                        .with_disabled(self.disabled);
                node.value = Some(self.cell_value(i));
                node.is_password = self.mask;
                Some(node)
            })
            .collect()
    }
}

impl Md3OtpField {
    /// The event with the required check around the handler.
    fn handle_event_checked(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        use iron_controls::widget_kit::field_validation::ValidationTrigger;
        // Leaving a required code checks that it was typed (and runs the
        // validators); typing re-checks an error that is showing, and runs
        // the validators again once they ran. A code that becomes complete
        // runs them at once.
        if matches!(event.kind, DomEventKind::Blur) && self.focused && !self.disabled {
            let was_invalid = self.status.validation_error().is_some();
            self.validate(ValidationTrigger::Blur);
            iron_controls::widget_kit::feedback::validated(
                was_invalid,
                self.status.validation_error().is_some(),
            );
            return self.handle_event_guarded(event, rect);
        }
        let showing = self.status.validation_error().is_some();
        if !showing && !self.validation.is_set() {
            return self.handle_event_guarded(event, rect);
        }
        let before = self.value();
        let response = self.handle_event_guarded(event, rect);
        if self.value() != before {
            if self.validation.is_set() && self.is_complete() {
                self.validate(ValidationTrigger::Submit);
            } else if showing || self.validation.is_armed() {
                self.validate(ValidationTrigger::Edit);
            }
        }
        response
    }

    /// The event with the brute-force protection around the handler.
    fn handle_event_guarded(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Brute-force protection around the original handler.
        #[cfg(feature = "security")]
        {
            if !self.disabled && self.attempt_blocks(event) {
                return EventResponse::Consumed;
            }
            let before = self.value();
            let response = self.handle_event_inner(event, rect);
            if self.value() != before {
                self.run_attempt();
            }
            response
        }
        #[cfg(not(feature = "security"))]
        self.handle_event_inner(event, rect)
    }

    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if !matches!(event.kind, DomEventKind::PointerMove { .. }) {
            self.marks.flags().mark(Dirty::PAINT);
        }
        // The box under the pointer, read only by the style of the hovered
        // state.
        let hover = match event.kind {
            DomEventKind::PointerMove { .. } if !self.disabled && self.fade.is_styled() => {
                self.cell_at(rect, event.client_x, event.client_y)
            }
            DomEventKind::PointerMove { .. }
            | DomEventKind::PointerLeave
            | DomEventKind::PointerCancel => None,
            _ => self.hover,
        };
        if hover != self.hover {
            self.hover = hover;
            if self.fade.is_styled() {
                self.marks.mark(Dirty::PAINT);
            }
        }
        if self.disabled {
            if matches!(event.kind, DomEventKind::Blur) {
                self.focused = false;
            }
            return EventResponse::Ignored;
        }
        match &event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                EventResponse::Handled
            }
            DomEventKind::Click | DomEventKind::PointerDown { .. } => {
                let (x, y) = (event.client_x, event.client_y);
                match self.cell_at(rect, x, y) {
                    Some(index) => {
                        self.focused = true;
                        self.focus = index;
                        EventResponse::Consumed
                    }
                    None => EventResponse::Ignored,
                }
            }
            DomEventKind::AccessibilityItem { target, activate } if *activate => {
                match self.cell_ids.iter().position(|id| id == target) {
                    Some(index) => self.move_focus(index),
                    None => EventResponse::Ignored,
                }
            }
            DomEventKind::AccessibilitySetValue(text) => self.distribute(text),
            DomEventKind::TextInput(text) if self.focused => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => self.type_char(c),
                    (Some(_), Some(_)) => self.distribute(text),
                    _ => EventResponse::Ignored,
                }
            }
            DomEventKind::KeyDown {
                key_code: code,
                ctrl,
                alt,
                ..
            } if self.focused => {
                let (code, ctrl, alt) = (*code, *ctrl, *alt);
                if alt {
                    return EventResponse::Ignored;
                }
                if ctrl {
                    if code != KEY_V {
                        return EventResponse::Ignored;
                    }
                    return match crate::services::widget_clipboard().get_text() {
                        Ok(text) => self.distribute(&text),
                        Err(_) => EventResponse::Ignored,
                    };
                }
                match key_code(event) {
                    Some(KEY_BACKSPACE) => self.backspace(),
                    Some(KEY_DELETE) => self.delete(),
                    Some(KEY_LEFT) => self.move_focus(self.focus.saturating_sub(1)),
                    Some(KEY_RIGHT) => self.move_focus(self.focus + 1),
                    Some(KEY_HOME) => self.move_focus(0),
                    Some(KEY_END) => self.move_focus(self.cells.len() - 1),
                    _ => EventResponse::Ignored,
                }
            }
            _ => EventResponse::Ignored,
        }
    }
}
