mod widget;

use super::sensitivity::Sensitivity;
use iron_engine_core::core::keyboard::vk;
use md3_design::color::{Argb, DynamicScheme};

use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::text_input::{
    AutofillHint, EnterAction, KeyboardKind, TextInputTraits,
};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::CssValue;
use iron_engine_core::html5::forms::{Html5FormValidator, ValidityState};
use iron_engine_core::html5::pattern::Pattern;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::edit::{
    CaretBlink, EditCommand, EditOutcome, InputFilter, LineLayout, ShapedLines, TextEditState,
    TextPos,
};
use iron_engine_core::text::layout::{CaretAffinity, TextCaret, TextLayout};

use super::*;
use crate::widget_kit::expressive_support::ExpressiveSpring;
use md3_design::motion::SpringPreset;

/// How far inside the trailing action the spinner of an asynchronous
/// validator sits, in dp (the room kept for it beside the action).
const VALIDATION_SPINNER_STEP: f32 = 40.0;

/// The value of a field as drawn while an input method composes:
/// the composition sits at the caret and pushes the rest of the value after
/// it.
struct ComposedLine {
    /// The value with the composition inside.
    text: String,
    /// Bytes of the composition in `text`.
    preedit: std::ops::Range<usize>,
    /// Left and right edges of the composition, from the start of the text.
    preedit_x: std::ops::Range<f32>,
    /// The caret: the composition's cursor.
    caret_x: f32,
}

/// The value line of a field for one paint: where the value text
/// starts, the room it has, its horizontal scroll, the caret and the
/// composition, measured once (see `Md3TextField::value_line`).
pub(crate) struct ValueLine {
    /// Left edge of the value text (after the prefix).
    text_x: f32,
    /// Room for the value between the affixes and paddings.
    text_width: f32,
    /// Horizontal scroll that keeps the caret visible.
    scroll: f32,
    /// The caret, after the scroll.
    caret_x: f32,
    /// How far right of `text_x - scroll` the value starts: `0.0` in
    /// LTR (adding it keeps every LTR position exact); in RTL, the room left
    /// of a value that fits, so it ends at the start (right) edge.
    shift: f32,
    /// The value as drawn while an input method composes.
    composed: Option<ComposedLine>,
}

impl ValueLine {
    /// Where the value's first glyph is drawn.
    fn origin(&self) -> f32 {
        self.text_x - self.scroll + self.shift
    }
}

/// Container style of a [`Md3TextField`] (MD3 text fields).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextFieldVariant {
    /// Transparent container with an outline and a floating label above the
    /// body (the notch). The default, as the old `Md3OutlinedTextField`.
    #[default]
    Outlined,
    /// `surface_container_highest` container with rounded top corners, the
    /// label inside the body and a bottom active indicator that thickens on
    /// focus (1 dp to 2 dp, Expressive spring).
    Filled,
    /// No outline, no fill and no indicator: for a field inside a box that
    /// already has a frame. The label is the hint while the field is empty
    /// (it never floats) and the theme's focus ring still marks the focus.
    Plain,
}

/// Action shown at the end of a [`Md3TextField`] (24 dp icon, 48 dp
/// target). It is published to assistive technology as a virtual button.
#[derive(Debug, Clone, PartialEq)]
pub enum TrailingAction {
    /// Clears the text (undoable, notifies `on_change`); shown only while
    /// there is text. Escape does not clear it: it bubbles, so a
    /// modal around the field closes.
    Clear,
    /// Shows or hides the password (`show_password`).
    ShowPassword,
    /// A custom icon button; the click calls the callback given to
    /// [`Md3TextField::with_trailing_icon`].
    Icon {
        /** Icon name (Material Symbol). */
        icon: &'static str,
        /** Accessible label of the button. */
        label: String,
    },
}

/// Callbacks and the host wake of a text field. They never take part
/// in equality (two fields with the same text are equal).
#[derive(Clone, Default)]
struct FieldHooks {
    on_change: Option<TextCallback>,
    on_submit: Option<TextCallback>,
    on_blur: Option<std::rc::Rc<dyn Fn()>>,
    on_trailing: Option<std::rc::Rc<dyn Fn()>>,
    wake: Option<HostWake>,
}

impl std::fmt::Debug for FieldHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FieldHooks")
            .field("on_change", &self.on_change.is_some())
            .field("on_submit", &self.on_submit.is_some())
            .field("on_blur", &self.on_blur.is_some())
            .field("on_trailing", &self.on_trailing.is_some())
            .finish_non_exhaustive()
    }
}

impl PartialEq for FieldHooks {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Measures the field as it is painted: a password shows one bullet per
/// grapheme, so carets and hit tests run on the bullets.
struct FieldLayout {
    shaped: ShapedLines,
    masked: bool,
}

impl FieldLayout {
    fn shown<'a>(&self, line: &'a str) -> std::borrow::Cow<'a, str> {
        if self.masked {
            std::borrow::Cow::Owned("•".repeat(iron_engine_core::text::grapheme_count(line)))
        } else {
            std::borrow::Cow::Borrowed(line)
        }
    }
}

impl LineLayout for FieldLayout {
    fn caret(&self, line: &str, col: usize, affinity: CaretAffinity) -> TextCaret {
        self.shaped.caret(&self.shown(line), col, affinity)
    }
    fn hit_test(&self, line: &str, x: f32) -> TextCaret {
        self.shaped.hit_test(&self.shown(line), x)
    }
    fn visual_neighbor(&self, line: &str, caret: TextCaret, right: bool) -> TextCaret {
        self.shaped.visual_neighbor(&self.shown(line), caret, right)
    }
}

/// MD3 text field: variants [`TextFieldVariant::Outlined`]
/// (border and floating notch, the default) and [`TextFieldVariant::Filled`]
/// (`surface_container_highest` container and a bottom indicator that thickens on
/// focus by spring), leading icon, trailing action ([`TrailingAction`]),
/// prefix and suffix, supporting text, and character counter.
///
/// MD3 type roles: input, placeholder, prefix and suffix `BodyLarge`;
/// floating label `BodySmall` (at rest inside the Filled variant, `BodyLarge`);
/// supporting text, error, and counter `BodySmall`.
///
/// ```
/// use iron_controls::inputs::{Md3TextField, TrailingAction};
/// let price = Md3TextField::filled("Price")
///     .with_prefix("R$")
///     .with_supporting_text("Value without taxes")
///     .with_trailing_action(TrailingAction::Clear)
///     .with_max_length(12);
/// assert_eq!(price.max_length(), Some(12));
/// ```
///
/// Editing goes through the [`TextEditState`] core (one line):
/// undo/redo with coalescing (Ctrl+Z, Ctrl+Y, Ctrl+Shift+Z),
/// word movement (Ctrl+arrows, Ctrl+Backspace/Delete), input
/// filter ([`with_input_filter`](Self::with_input_filter)) and the callbacks
/// `on_change`, `on_submit` and `on_blur`. The caret blinks on a conductor
/// timer only while focused. What the field draws is read through
/// getters and changed through setters that mark (`set_value`,
/// `set_cursor_pos`, `set_error`...).
#[derive(Debug, Clone, PartialEq)]
pub struct Md3TextField {
    /// Explicit changes over the theme's `TextField` / `TextFieldFilled` slot.
    style: crate::widget_kit::style::StyleOverride,
    /// Change between the styles of two interaction states.
    fade: crate::widget_kit::state_fade::StateFade,
    /// The pointer is over the field.
    hovered: bool,
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// The layout direction of the last layout. In RTL the leading
    /// icon, label, notch and prefix sit at the right, the trailing action,
    /// suffix and counter at the left, and the value is aligned to the right;
    /// paint, hit testing, the IME area and the accessibility geometry all
    /// read this one mirror.
    rtl: bool,
    /// Not laid out yet (a rebuilt instance may adopt the focus once).
    fresh: bool,
    /// Whether the field is disabled.
    disabled: bool,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)).
    autofocus: crate::widget_kit::autofocus::Autofocus,
    /// Whether the field is read-only.
    is_readonly: bool,
    text_run: WidgetId,
    text_fragment_ids: std::cell::RefCell<Vec<WidgetId>>,
    /// Selection anchor, if a selection exists.
    selection_anchor: Option<usize>,
    selecting: bool,
    suppress_selection_click: bool,
    /// Widget identifier.
    pub id: WidgetId,
    /// Floating label text.
    label: String,
    /// Current text value.
    value: String,
    /// Placeholder shown when the value is empty.
    placeholder: String,
    /// The error, the required flag and the supporting text, with the
    /// result of the field's own validation.
    status: crate::widget_kit::field_status::FieldStatus,
    /// The app's validators ([`with_validator`](Self::with_validator),
    /// [`with_async_validator`](Self::with_async_validator)) and their runs;
    /// their message goes in the status's own-validation slot.
    validation: crate::widget_kit::field_validation::FieldValidation,
    /// Whether the field has focus.
    is_focused: bool,
    /// Whether the value is validated as an email address.
    validate_as_email: bool,
    /// Pattern the whole value must match, with the message shown when it does not.
    pattern: Option<(Pattern, String)>,
    /// Whether the value is masked as a password.
    is_password: bool,
    /// Whether the password is currently revealed.
    show_password: bool,
    /// Sensitive content (see [`Md3TextField::with_sensitive`]).
    sensitive: Sensitivity,
    /// Current validity state.
    validity: ValidityState,
    /// Cursor position in the value.
    cursor_pos: usize,
    /// Cursor affinity at line wrap.
    cursor_affinity: iron_engine_core::text::layout::CaretAffinity,
    /// Text under IME composition, not yet committed.
    preedit_text: Option<String>,
    /// The caret inside the composition, in bytes of
    /// `preedit_text` (the end of it when the input method gives none).
    preedit_cursor: Option<usize>,
    /// Editing core (history, motions, filter); mirrored by the value and caret fields.
    edit: TextEditState,
    blink: CaretBlink,
    hooks: FieldHooks,
    /// Reactive sources (None = fixed); `value_bind` is two-way.
    value_bind: Option<Bind<String>>,
    disabled_bind: Option<Bind<bool>>,
    /// Cursor over the widget while enabled and disabled
    /// ([`with_cursor`](Self::with_cursor)).
    pub cursor: iron_engine_core::core::cursor::WidgetCursor,
    /// Container style.
    variant: TextFieldVariant,
    /// 24 dp icon at the start of the body.
    leading_icon: Option<&'static str>,
    /// Action at the end of the body.
    trailing_action: Option<TrailingAction>,
    /// The widest a field outside a group gets; `None` takes all the
    /// room given.
    max_width: iron_engine_core::css::MaxWidth,
    /// Text before the value (`BodyLarge`, e.g. "R$").
    prefix: String,
    /// Text after the value (`BodyLarge`, e.g. "kg").
    suffix: String,
    /// Search text whose matches are marked in the label and the
    /// supporting text (the field paints every frame).
    search: Option<iron_engine_core::core::graph::Signal<String>>,
    /// Maximum length in graphemes; shows the "n/max" counter.
    max_length: Option<usize>,
    /// Graphemes the counter shows when the owner counts its own text
    /// (a text area keeps only a stand-in value here); `None` counts `value`.
    counted_length: Option<usize>,
    /// Inside an [`Md3InputGroup`]: the group paints the shape and support row.
    grouped: bool,
    /// Inline input of a [`Md3ChipsField`]: one chip-height line,
    /// no label, no padding, no shape (the chips field paints the shape).
    inline: bool,
    trailing_id: WidgetId,
    strings: &'static UiStrings,
    /// The interaction events reported to the app (hover and focus) and the
    /// signals they are published to.
    interaction: crate::widget_kit::interaction_events::InteractionEvents,
    /// What the app set over the derived text-input traits.
    input_traits: crate::widget_kit::text_input::TextInputOverrides,
    /// The keyboard the installed key filter asks for (digits only).
    filter_keyboard: Option<KeyboardKind>,
    /// Focus progress of the Filled active indicator (0 = 1 dp, 1 = 2 dp).
    indicator: ExpressiveSpring,
    /// Label float progress of the label-inside layout (0 = resting).
    float: ExpressiveSpring,
    motion_ready: bool,
    /// Marks for the `tick` scheduler (see `tick_idle`);
    /// also the retained layout (see `layout_clean`).
    marks: Retained,
    /// Marks the field for repaint when the search query changes.
    search_repaint: SearchRepaint,
}

/// The subscription of [`Md3TextField::with_search_highlight`] that
/// marks the field when the query changes. Plumbing, not state: shared by
/// clones, and every value compares equal.
#[derive(Debug, Clone, Default)]
struct SearchRepaint {
    _watch: Option<std::rc::Rc<crate::search_highlight::SearchHighlight>>,
}

impl PartialEq for SearchRepaint {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Characters accepted by [`Md3TextField::with_key_filter`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyFilter {
    /// Digits and `-`.
    Int,
    /// Digits, `-`, `,` and `.`.
    Num,
    /// Letters.
    Alpha,
    /// Letters and digits.
    Alphanum,
    /// Exactly the characters listed.
    Chars(String),
}

impl KeyFilter {
    fn allows(&self, c: char) -> bool {
        match self {
            KeyFilter::Int => c.is_ascii_digit() || c == '-',
            KeyFilter::Num => c.is_ascii_digit() || matches!(c, '-' | ',' | '.'),
            KeyFilter::Alpha => c.is_alphabetic(),
            KeyFilter::Alphanum => c.is_alphanumeric(),
            KeyFilter::Chars(allowed) => allowed.contains(c),
        }
    }
}

impl Md3TextField {
    crate::interaction_event_builders!(field interaction, hover_focus);
    crate::text_input_builders!(field input_traits);

    /// The interaction events of the field, for a component that wraps it
    /// (`interaction_event_builders!(delegate ..)`).
    pub fn interaction_events(&self) -> &crate::widget_kit::interaction_events::InteractionEvents {
        &self.interaction
    }

    /// The interaction events of the field, to set a callback or the
    /// signals from a component that wraps it.
    pub fn interaction_events_mut(
        &mut self,
    ) -> &mut crate::widget_kit::interaction_events::InteractionEvents {
        &mut self.interaction
    }

    /// The field takes text now: enabled, editable and focused. The one
    /// gate of [`Widget::ime_caret_area`](iron_engine_core::core::widget::Widget::ime_caret_area)
    /// and of the text-input traits.
    pub fn edits_text(&self) -> bool {
        !self.disabled && !self.is_readonly && self.is_focused
    }

    /// The text-input traits the field derives from its own configuration,
    /// before what the app set (see [`with_keyboard`](Self::with_keyboard)):
    /// a password is secret with the password keyboard, a sensitive field
    /// is secret, an e-mail field takes the e-mail keyboard and autofill, a
    /// digits-only key filter the number or decimal keyboard, and a field
    /// with a submit callback labels Enter as done.
    pub fn derived_text_input_traits(&self) -> TextInputTraits {
        let mut traits = if self.is_password {
            TextInputTraits::password()
        } else {
            TextInputTraits::new().with_secret(self.sensitive.on)
        };
        if !self.is_password {
            if self.validate_as_email {
                traits = traits
                    .with_keyboard(KeyboardKind::Email)
                    .with_autofill(AutofillHint::Email);
            } else if let Some(keyboard) = self.filter_keyboard {
                traits = traits.with_keyboard(keyboard);
            }
        }
        if self.hooks.on_submit.is_some() {
            traits = traits.with_enter(EnterAction::Done);
        }
        traits
    }

    /// The traits reported to the host while the field edits text: the
    /// derived ones, changed by `adjust` (a wrapper that knows more: a
    /// number field, a search box), with what the app set on top. `None`
    /// while the field takes no text.
    pub fn text_input_traits_with(
        &self,
        adjust: impl FnOnce(TextInputTraits) -> TextInputTraits,
    ) -> Option<TextInputTraits> {
        self.edits_text().then(|| {
            self.input_traits
                .apply(adjust(self.derived_text_input_traits()))
        })
    }

    /// M3 text field input text, placeholder and IME pre-edit: body-large.
    fn input_style(&self) -> TypeStyle {
        self.metrics.type_style(TypeRole::BodyLarge)
    }
    /// M3 populated (floating) label: body-small.
    fn label_style(&self) -> TypeStyle {
        self.metrics.type_style(TypeRole::BodySmall)
    }
    /// M3 supporting/error text: body-small.
    fn supporting_style(&self) -> TypeStyle {
        self.metrics.type_style(TypeRole::BodySmall)
    }
    fn field_layout(&self) -> FieldLayout {
        FieldLayout {
            shaped: ShapedLines::new(self.input_style().size),
            masked: self.is_password && !self.show_password,
        }
    }

    /// Brings the editing core up to date with the mirror fields
    /// (which the setters may have changed).
    fn load_edit(&mut self) {
        if self.edit.line(0) != self.value || self.edit.line_count() != 1 {
            self.edit.replace_text(&self.value);
        }
        let count = iron_engine_core::text::grapheme_count(&self.value);
        let cursor = TextPos::new(0, self.cursor_pos.min(count));
        let anchor = self.selection_anchor.map(|a| TextPos::new(0, a.min(count)));
        if self.edit.cursor() != cursor {
            self.edit.set_cursor(cursor, false);
        }
        if self.edit.anchor() != anchor {
            self.edit.set_anchor(anchor);
        }
        self.edit.affinity = self.cursor_affinity;
        self.edit.set_preedit(self.preedit_text.as_deref());
        self.edit.set_readonly(self.is_readonly || self.disabled);
    }

    /// Copies the editing core back to the mirror fields.
    fn store_edit(&mut self) {
        if self.edit.line(0) != self.value {
            self.value = self.edit.line(0).to_owned();
        }
        self.cursor_pos = self.edit.cursor().col;
        self.selection_anchor = self.edit.anchor().map(|a| a.col);
        self.cursor_affinity = self.edit.affinity;
        self.preedit_text = self.edit.preedit().map(str::to_owned);
    }

    /// Runs one editing command against the core and mirrors the result.
    fn run(&mut self, command: EditCommand) -> EditOutcome {
        let Some(command) = self.limit(command) else {
            return EditOutcome::Rejected;
        };
        self.load_edit();
        let layout = self.field_layout();
        let outcome = self.edit.apply(command, &layout);
        self.store_edit();
        if self.is_secret() {
            self.edit.clear_history();
        }
        if matches!(outcome, EditOutcome::Edited | EditOutcome::Moved) && self.is_focused {
            self.blink.restart(self.hooks.wake.as_ref());
            self.note_tick_state();
        }
        outcome
    }

    fn notify_change(&self) {
        if let Some(callback) = &self.hooks.on_change {
            callback(&self.value);
        }
    }

    /// Creates a text field with the given label.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            metrics: Default::default(),
            rtl: false,
            fresh: true,
            disabled: false,
            autofocus: crate::widget_kit::autofocus::Autofocus::NONE,
            is_readonly: false,
            text_run: WidgetId::next(),
            text_fragment_ids: Default::default(),
            selection_anchor: None,
            selecting: false,
            suppress_selection_click: false,
            id: WidgetId::next(),
            label: label.into(),
            value: String::new(),
            placeholder: String::new(),
            status: crate::widget_kit::field_status::FieldStatus::new(),
            validation: crate::widget_kit::field_validation::FieldValidation::new(),
            is_focused: false,
            interaction: crate::widget_kit::interaction_events::InteractionEvents::NONE,
            input_traits: crate::widget_kit::text_input::TextInputOverrides::NONE,
            filter_keyboard: None,
            validate_as_email: false,
            pattern: None,
            is_password: false,
            show_password: false,
            sensitive: Sensitivity::default(),
            validity: ValidityState::default(),
            cursor_pos: 0,
            cursor_affinity: Default::default(),
            preedit_text: None,
            preedit_cursor: None,
            edit: TextEditState::new().with_single_line(true),
            blink: CaretBlink::new(),
            hooks: FieldHooks::default(),
            value_bind: None,
            disabled_bind: None,
            cursor: iron_engine_core::core::cursor::WidgetCursor::new(Some(
                iron_engine_core::core::cursor::CursorIcon::Text,
            )),
            variant: TextFieldVariant::Outlined,
            leading_icon: None,
            trailing_action: None,
            max_width: iron_engine_core::css::MaxWidth::dp(320.0),
            prefix: String::new(),
            suffix: String::new(),
            search: None,
            max_length: None,
            counted_length: None,
            grouped: false,
            inline: false,
            trailing_id: WidgetId::next(),
            strings: UiStrings::of(Locale::default()),
            indicator: ExpressiveSpring::new(0.0, SpringPreset::FastEffects, 0.001),
            float: ExpressiveSpring::new(0.0, SpringPreset::FastSpatial, 0.001),
            motion_ready: false,
            style: crate::widget_kit::style::StyleOverride::NONE,
            fade: Default::default(),
            hovered: false,
            marks: Retained::new(),
            search_repaint: SearchRepaint::default(),
        }
    }

    /// Everything the layout reads besides the context: the label,
    /// the support row (error or supporting text, counter) and the shape of
    /// the field. Compared around an event (and by wrappers, see
    /// [`Md3TextField::retained_keys`]) to mark what the event changed.
    fn layout_key(&self) -> u64 {
        iron_engine_core::layout::layout_key(&(
            &self.label,
            self.status.layout_key(),
            self.max_length,
            self.label_inside(),
            self.label_above(),
            self.plain_hint(),
            self.grouped,
            self.inline,
            self.max_width.key(),
        ))
    }

    /// What the field shows beyond its layout, to mark a repaint when
    /// an event changed it (some changes answer `Ignored`, such as a press
    /// outside that blurs the field).
    fn paint_key(&self) -> u64 {
        iron_engine_core::layout::layout_key(&(
            self.is_focused,
            self.disabled,
            &self.value,
            self.cursor_pos,
            self.selection_anchor,
            &self.preedit_text,
            self.preedit_cursor,
            self.show_password,
            self.status.is_invalid(),
            self.blink.visible(),
            self.validation.is_validating(),
        ))
    }

    /// The layout and paint keys, for a widget that wraps the field
    /// and changes it outside the field's events (a number field
    /// reformatting its value, a password field cleared after a failed
    /// attempt): read them before the change and give them to
    /// [`Md3TextField::mark_changes`] after it. The setters mark on
    /// their own; this still covers the field's events driven by a wrapper.
    pub(crate) fn retained_keys(&self) -> (u64, u64) {
        (self.layout_key(), self.paint_key())
    }

    /// Marks what changed since `before` (from
    /// [`Md3TextField::retained_keys`]): the layout and the paint when the
    /// layout key changed, else the paint when the paint key changed.
    pub(crate) fn mark_changes(&self, before: (u64, u64)) {
        let (laid, painted) = before;
        if self.layout_key() != laid {
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        } else if self.paint_key() != painted {
            self.marks.mark(Dirty::PAINT);
        }
    }

    // ---- what the field draws, read and changed through setters
    // that mark. The marks follow the event path (`mark_changes`): a field in
    // the layout key marks the layout, the others the paint. Each setter
    // marks only on a change, so a wrapper syncing every frame marks nothing
    // at rest.

    /// Current text value.
    pub fn value(&self) -> &str {
        &self.value
    }

    /// A new text value; the caret and the selection are left as they are
    /// (they are clamped when used). Repaints the field.
    ///
    /// A field whose own validation had rejected the old value validates the
    /// new one, so a value put back by the app or by the component that owns
    /// the field (a number restored on blur) does not stay marked invalid.
    /// A field whose app validators already ran (a blur or a submit) runs
    /// them again on the new value. A field with no validation error and no
    /// validator run yet is not validated by this.
    pub fn set_value(&mut self, value: impl Into<String>) {
        let value = value.into();
        if self.value != value {
            self.value = value;
            self.marks.mark(Dirty::PAINT);
            self.revalidate_if_invalid();
        }
    }

    /// Validates the value again when the field's own validation holds an
    /// error for the value it replaced, or when its validators already ran.
    fn revalidate_if_invalid(&mut self) {
        if !self.validity().valid() || self.validation.is_armed() {
            self.revalidate_on(crate::widget_kit::field_validation::ValidationTrigger::Value);
        }
    }

    /// Floating label text.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// A new label (lays the field out again: the label may wrap).
    pub fn set_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        if self.label != label {
            self.label = label;
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Placeholder shown when the value is empty.
    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }

    /// A new placeholder (repaints the field).
    pub fn set_placeholder(&mut self, placeholder: impl Into<String>) {
        let placeholder = placeholder.into();
        if self.placeholder != placeholder {
            self.placeholder = placeholder;
            self.marks.mark(Dirty::PAINT);
        }
    }

    /// The message of the component that owns the field
    /// ([`set_validation_error`](Self::set_validation_error)), else the one
    /// of the field's own validation (a required field left empty, a value
    /// that is not an e-mail address, a pattern that does not match).
    pub fn validation_error(&self) -> Option<&str> {
        self.status.owner_error().or(self.status.validation_error())
    }

    /// The error recorded by the component that owns this field
    /// ([`set_validation_error`](Self::set_validation_error)).
    pub fn owner_error(&self) -> Option<&str> {
        self.status.owner_error()
    }

    /// Records an error found by the component that owns this field (a date
    /// that does not parse, a number out of range), or clears it. It has a
    /// slot of its own, apart from the app's [`set_error`](Self::set_error)
    /// and from the field's own validation: none erases another, the app's
    /// message shows first, then this one, and clearing it uncovers the
    /// field's own result as it was.
    pub fn set_validation_error(&mut self, error: Option<String>) {
        if self.status.set_owner_error(error) {
            self.marks
                .mark(crate::widget_kit::field_status::STATUS_DIRTY);
        }
    }

    /// The label as shown: with the required marker after it on a required
    /// field.
    pub fn shown_label(&self) -> std::borrow::Cow<'_, str> {
        self.status.label(&self.label)
    }

    /// The required check of a component that edits its own text and shows
    /// its status through this field: `filled` says whether it has a value.
    /// A required field left empty gets the localized error; see
    /// [`FieldStatus::check_required`](crate::widget_kit::field_status::FieldStatus::check_required).
    pub fn check_required(&mut self, filled: bool, strings: &UiStrings) {
        if self.status.check_required(filled, strings) {
            self.marks
                .mark(crate::widget_kit::field_status::STATUS_DIRTY);
        }
    }

    /// Applies what the reactive sources of the status changed, for a
    /// component that paints through this field without ticking it; `true`
    /// when the status changed.
    pub fn sync_status(&mut self) -> bool {
        let changed = self.status.sync();
        if changed {
            self.marks
                .mark(crate::widget_kit::field_status::STATUS_DIRTY);
        }
        changed
    }

    /// Hands the host's wake to the reactive sources of the status, for a
    /// component that does not forward `set_wakeup_notifier` to this field.
    pub fn set_status_wake(&self, wake: &std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.status.set_wake(wake);
    }

    /// Records the result of the field's own validation. A missing required
    /// value is recorded as the required check, which the status clears when
    /// the field becomes optional.
    fn set_validation(&mut self, validity: ValidityState, message: Option<String>) {
        self.validity = validity;
        let changed = if validity.value_missing {
            self.status.set_value_missing(message)
        } else {
            self.status.set_validation(!validity.valid(), message)
        };
        if changed {
            self.marks
                .mark(crate::widget_kit::field_status::STATUS_DIRTY);
        }
    }

    /// Whether the field is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Disables or enables the field (a disabled field loses its focus and
    /// composition at its next layout, which this marks).
    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
            // A disabled field reports no hover and no focus.
            self.interaction.sync(self.interaction_snapshot());
        }
    }

    /// Whether the field is read-only.
    pub fn is_readonly(&self) -> bool {
        self.is_readonly
    }

    /// Makes the field read-only or editable (marks its layout, which drops
    /// a composition in progress).
    pub fn set_readonly(&mut self, readonly: bool) {
        if self.is_readonly != readonly {
            self.is_readonly = readonly;
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Whether the field has focus.
    pub fn is_focused(&self) -> bool {
        self.is_focused
    }

    /// Paints the field as focused or not, without moving the window's
    /// focus (for a widget that draws through a field, or a test).
    pub fn set_focused(&mut self, focused: bool) {
        if self.is_focused != focused {
            self.is_focused = focused;
            self.marks.mark(Dirty::PAINT);
            self.interaction.sync(self.interaction_snapshot());
        }
    }

    /// Whether the theme or the instance has a state style for the field (as
    /// of the last `layout` or [`Self::sync_state_style`]). A wrapper that
    /// paints the field's shape repaints on a state change only when it is
    /// `true`.
    pub fn has_state_style(&self) -> bool {
        self.fade.is_styled()
    }

    /// Whether the pointer is over the field.
    pub fn is_hovered(&self) -> bool {
        self.hovered
    }

    /// Tells the field the pointer is over it or not, for a widget that
    /// paints its shape through the field and owns the hover area. Only the
    /// style of the hovered state reads it.
    pub fn set_hovered(&mut self, hovered: bool) {
        if self.hovered != hovered {
            self.hovered = hovered;
            self.note_tick_state();
            self.interaction.sync(self.interaction_snapshot());
        }
    }

    /// Hovered and focused now, for the interaction events. The field has
    /// no pressed state: a press places the caret.
    pub(crate) fn interaction_snapshot(
        &self,
    ) -> crate::widget_kit::interaction_events::InteractionSnapshot {
        let live = !self.disabled;
        crate::widget_kit::interaction_events::InteractionSnapshot::new(
            live && self.hovered,
            false,
            live && self.is_focused,
        )
    }

    /// The interaction state the style by state answers to: hovered, focused
    /// (the field has the focus), disabled and error
    /// ([`is_invalid`](Self::is_invalid)).
    pub fn interaction_state(&self) -> md3_design::app_style::InteractionState {
        let live = !self.disabled;
        md3_design::app_style::InteractionState::REST
            .hovered(live && self.hovered)
            .focused(live && self.is_focused)
            .disabled(self.disabled)
            .error(self.status.is_invalid())
    }

    /// Records whether the theme of `ctx` or the instance has state patches
    /// for the field's slot. The field's own `layout` calls it; a wrapper
    /// that paints its shape through the field without laying it out calls
    /// it from its `layout`.
    pub fn sync_state_style(&mut self, ctx: &iron_engine_core::css::values::CssContext) {
        let state = self.interaction_state();
        if self
            .fade
            .sync(self.shape_slot(), &self.style, ctx, || state)
        {
            self.marks.mark(Dirty::PAINT);
            self.note_tick_state();
        }
    }

    /// What the theme or the instance sets for the current interaction
    /// state, for a body `height` dp tall; empty when nothing is set.
    pub fn state_mix(
        &self,
        theme: &ThemeManager,
        height: f32,
    ) -> crate::widget_kit::state_fade::StateMix {
        self.fade
            .mix(theme, self.shape_slot(), &self.style, height, || {
                self.interaction_state()
            })
    }

    /// Whether the value is validated as an email address.
    pub fn validates_as_email(&self) -> bool {
        self.validate_as_email
    }

    /// Validates the value as an email address, or not.
    pub fn set_validate_as_email(&mut self, email: bool) {
        if self.validate_as_email != email {
            self.validate_as_email = email;
            self.marks.mark(Dirty::PAINT);
        }
    }

    /// Whether the value is masked as a password.
    pub fn is_password(&self) -> bool {
        self.is_password
    }

    /// Masks the value as a password, or not (a password keeps no undo
    /// history; see [`with_password`](Self::with_password)).
    pub fn set_password(&mut self, password: bool) {
        if password {
            self.edit.clear_history();
            self.keep_source_secret();
        }
        if self.is_password != password {
            self.is_password = password;
            self.marks.mark(Dirty::PAINT);
        }
    }

    /// Whether the password is currently revealed.
    pub fn shows_password(&self) -> bool {
        self.show_password
    }

    /// Reveals or masks the password (repaints the field).
    pub fn set_show_password(&mut self, show: bool) {
        if self.show_password != show {
            self.show_password = show;
            self.marks.mark(Dirty::PAINT);
        }
    }

    /// Current validity state. `value_missing` follows the status: it is
    /// `false` once the field is optional, whatever the last validation
    /// found.
    pub fn validity(&self) -> ValidityState {
        ValidityState {
            value_missing: self.validity.value_missing && self.status.is_value_missing(),
            ..self.validity
        }
    }

    /// A validity state set by the owner (the field's own validation sets
    /// it too); an invalid state paints the error colors.
    pub fn set_validity(&mut self, validity: ValidityState) {
        if self.validity() != validity {
            let message = self.status.validation_error().map(str::to_owned);
            self.set_validation(validity, message);
            self.marks.mark(Dirty::PAINT);
        }
    }

    /// Empties the value, overwriting its bytes with zeros first (a password
    /// cleared after a failed attempt), and puts the caret at the start with
    /// no selection.
    pub fn zeroize_value(&mut self) {
        zeroize_string(&mut self.value);
        self.cursor_pos = 0;
        self.selection_anchor = None;
        self.marks.mark(Dirty::PAINT);
    }

    /// Cursor position in the value, in graphemes.
    pub fn cursor_pos(&self) -> usize {
        self.cursor_pos
    }

    /// Moves the caret (in graphemes; clamped to the value when used).
    pub fn set_cursor_pos(&mut self, pos: usize) {
        if self.cursor_pos != pos {
            self.cursor_pos = pos;
            self.marks.mark(Dirty::PAINT);
        }
    }

    /// Selection anchor, if a selection exists.
    pub fn selection_anchor(&self) -> Option<usize> {
        self.selection_anchor
    }

    /// Sets or clears the selection anchor (the selection runs from it to
    /// the caret).
    pub fn set_selection_anchor(&mut self, anchor: Option<usize>) {
        if self.selection_anchor != anchor {
            self.selection_anchor = anchor;
            self.marks.mark(Dirty::PAINT);
        }
    }

    /// Cursor affinity at line wrap.
    pub fn cursor_affinity(&self) -> iron_engine_core::text::layout::CaretAffinity {
        self.cursor_affinity
    }

    /// A new caret affinity at line wrap (repaints the field).
    pub fn set_cursor_affinity(&mut self, affinity: iron_engine_core::text::layout::CaretAffinity) {
        if self.cursor_affinity != affinity {
            self.cursor_affinity = affinity;
            self.marks.mark(Dirty::PAINT);
        }
    }

    /// Text under IME composition, not yet committed.
    pub fn preedit_text(&self) -> Option<&str> {
        self.preedit_text.as_deref()
    }

    /// A composition in progress, or none (repaints the field).
    pub fn set_preedit_text(&mut self, preedit: Option<String>) {
        if self.preedit_text != preedit {
            self.preedit_text = preedit;
            self.marks.mark(Dirty::PAINT);
        }
    }

    /// Container style.
    pub fn variant(&self) -> TextFieldVariant {
        self.variant
    }

    /// A new container style (the label moves inside or out: lays the field
    /// out again).
    pub fn set_variant(&mut self, variant: TextFieldVariant) {
        if self.variant != variant {
            self.variant = variant;
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// 24 dp icon at the start of the body, if any.
    pub fn leading_icon(&self) -> Option<&'static str> {
        self.leading_icon
    }

    /// A new leading icon, or none.
    pub fn set_leading_icon(&mut self, icon: Option<&'static str>) {
        if self.leading_icon != icon {
            self.leading_icon = icon;
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Action at the end of the body, if any.
    pub fn trailing_action(&self) -> Option<&TrailingAction> {
        self.trailing_action.as_ref()
    }

    /// A new trailing action, or none. [`TrailingAction::ShowPassword`]
    /// also makes the field a password field, as
    /// [`with_trailing_action`](Self::with_trailing_action) does.
    pub fn set_trailing_action(&mut self, action: Option<TrailingAction>) {
        if action == Some(TrailingAction::ShowPassword) {
            self.set_password(true);
        }
        if self.trailing_action != action {
            self.trailing_action = action;
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Text before the value (`BodyLarge`, e.g. "R$").
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// A new text before the value.
    pub fn set_prefix(&mut self, prefix: impl Into<String>) {
        let prefix = prefix.into();
        if self.prefix != prefix {
            self.prefix = prefix;
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Text after the value (`BodyLarge`, e.g. "kg").
    pub fn suffix(&self) -> &str {
        &self.suffix
    }

    /// A new text after the value.
    pub fn set_suffix(&mut self, suffix: impl Into<String>) {
        let suffix = suffix.into();
        if self.suffix != suffix {
            self.suffix = suffix;
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Maximum length in graphemes, if any (it shows the "n/max" counter).
    pub fn max_length(&self) -> Option<usize> {
        self.max_length
    }

    /// A new maximum length, or none (the counter row may appear or go:
    /// lays the field out again). The value is not cut.
    pub fn set_max_length(&mut self, max: Option<usize>) {
        if self.max_length != max {
            self.max_length = max;
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Graphemes the counter shows instead of counting the value, for an
    /// owner that keeps its text elsewhere (a text area); `None` counts the
    /// value again. Repaints only when the number changes.
    pub fn set_counted_length(&mut self, count: Option<usize>) {
        if self.counted_length != count {
            self.counted_length = count;
            if self.max_length.is_some() {
                self.marks.mark(Dirty::PAINT);
            }
        }
    }

    /// Outlined field (the default variant); same as [`new`](Self::new).
    /// ```
    /// use iron_controls::inputs::Md3TextField;
    ///
    /// let name = Md3TextField::outlined("Name").with_placeholder("E.g. Ann");
    /// # let _ = name;
    /// ```
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn outlined(label: impl Into<String>) -> Self {
        Self::new(label)
    }

    /// Filled field ([`TextFieldVariant::Filled`]).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn filled(label: impl Into<String>) -> Self {
        Self::new(label).with_variant(TextFieldVariant::Filled)
    }
    style_override_builders!(marks);

    /// Sets the container variant.
    pub fn with_variant(mut self, variant: TextFieldVariant) -> Self {
        self.variant = variant;
        self
    }

    with_max_width_builder!(
        /// The widest the field gets, in dp. The default is 320;
        /// `None` lets it take all the room its container gives. A value
        /// that is not a positive number counts as `None`. A field inside an
        /// [`Md3InputGroup`](crate::inputs::Md3InputGroup) takes the room the
        /// group leaves and ignores this.
        field max_width
    );

    /// 24 dp icon at the start (an `Md3IconPaths` path).
    pub fn with_leading_icon(mut self, icon: &'static str) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    /// Action at the end. [`TrailingAction::ShowPassword`] also makes the
    /// field a password field.
    pub fn with_trailing_action(mut self, action: TrailingAction) -> Self {
        if action == TrailingAction::ShowPassword {
            self.is_password = true;
            self.keep_source_secret();
        }
        self.trailing_action = Some(action);
        self
    }

    /// Custom trailing icon button; `label` names it for assistive technology.
    pub fn with_trailing_icon(
        mut self,
        icon: &'static str,
        label: impl Into<String>,
        on_click: impl Fn() + 'static,
    ) -> Self {
        self.trailing_action = Some(TrailingAction::Icon {
            icon,
            label: label.into(),
        });
        self.hooks.on_trailing = Some(std::rc::Rc::new(on_click));
        self
    }

    /// Sensitive field. No undo history is kept, copy and cut are
    /// refused (unless [`with_sensitive_copy`](Self::with_sensitive_copy)) and
    /// the text is overwritten with zeros when the field is dropped. Password
    /// fields are always zeroed on drop.
    pub fn with_sensitive(mut self, sensitive: bool) -> Self {
        self.sensitive.on = sensitive;
        if sensitive {
            self.edit.clear_history();
            self.keep_source_secret();
        }
        self
    }

    /// A sensitive field that may be copied; the clipboard is cleared
    /// `clear_after` later if it still holds the copied text (one timer, no polling).
    pub fn with_sensitive_copy(mut self, clear_after: std::time::Duration) -> Self {
        self.sensitive.on = true;
        self.sensitive.copy_clear = Some(clear_after);
        self.edit.clear_history();
        self.keep_source_secret();
        self
    }

    /// The field holds sensitive content: it was made sensitive, or
    /// it is a password field.
    pub fn is_sensitive(&self) -> bool {
        self.is_secret()
    }

    /// The one rule for what a secret field keeps. A password is
    /// always secret, however it became one (`with_password`, the
    /// `ShowPassword` action or `set_password`): no undo history, zeroed
    /// on drop.
    pub(super) fn is_secret(&self) -> bool {
        self.sensitive.on || self.is_password
    }

    /// Copy and cut are refused: always for a password, and for a sensitive
    /// field unless [`with_sensitive_copy`](Self::with_sensitive_copy).
    fn blocks_copy(&self) -> bool {
        self.is_password || self.sensitive.blocks_copy()
    }

    /// Undo steps kept (always 0 for a sensitive field).
    pub fn undo_len(&self) -> usize {
        self.edit.undo_len()
    }

    /// Password field: one bullet per grapheme, never copied, no undo history,
    /// zeroed on drop (see [`is_sensitive`](Self::is_sensitive)).
    pub fn with_password(mut self, password: bool) -> Self {
        self.is_password = password;
        if password {
            self.edit.clear_history();
            self.keep_source_secret();
        }
        self
    }

    /// Sets the text shown before the value.
    pub fn with_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// Sets the text shown after the value.
    pub fn with_suffix(mut self, suffix: impl Into<String>) -> Self {
        self.suffix = suffix.into();
        self
    }

    /// Marks the matches of `query` in the label and in the
    /// supporting text (not in an error), for the settings page search. A
    /// new query marks the field for repaint.
    pub fn with_search_highlight(
        mut self,
        query: iron_engine_core::core::graph::Signal<String>,
    ) -> Self {
        self.search = Some(query);
        self.search_repaint = SearchRepaint {
            _watch: Some(std::rc::Rc::new(
                crate::search_highlight::SearchHighlight::new(query, self.marks.flags()),
            )),
        };
        self.marks.mark(Dirty::PAINT);
        self
    }

    /// Search matches of `text` (empty without a search).
    fn search_marks(&self, text: &str) -> Vec<std::ops::Range<usize>> {
        crate::search_highlight::query_ranges(self.search, text)
    }

    crate::field_status_builders!(field status, retained marks);
    crate::autofocus!(builders field autofocus);
    crate::field_status_builders!(validators field validation, flags |this| this.marks.handle());

    /// Maximum length in graphemes: longer input is cut, and the "n/max"
    /// counter shows under the body.
    pub fn with_max_length(mut self, max: usize) -> Self {
        self.max_length = Some(max);
        self
    }

    /// The counter text ("3/20"), when there is a maximum length.
    pub fn counter_text(&self) -> Option<String> {
        self.max_length.map(|max| {
            let count = self
                .counted_length
                .unwrap_or_else(|| iron_engine_core::text::grapheme_count(&self.value));
            format!("{count}/{max}")
        })
    }

    /// Supporting row text: the error, else the supporting text.
    pub fn support_text(&self) -> Option<&str> {
        self.status.support_text()
    }

    /// The trailing action is visible now (Clear only with text).
    pub fn trailing_visible(&self) -> bool {
        match &self.trailing_action {
            None => false,
            Some(TrailingAction::Clear) => {
                !self.value.is_empty() && !self.disabled && !self.is_readonly
            }
            Some(_) => true,
        }
    }

    /// Id of the virtual button published for the trailing action.
    pub fn trailing_action_id(&self) -> WidgetId {
        self.trailing_id
    }

    /// Label of the trailing action for assistive technology.
    pub fn trailing_label(&self) -> Option<String> {
        Some(match self.trailing_action.as_ref()? {
            TrailingAction::Clear => self.strings.clear_text.to_owned(),
            TrailingAction::ShowPassword if self.show_password => {
                self.strings.hide_password.to_owned()
            }
            TrailingAction::ShowPassword => self.strings.show_password.to_owned(),
            TrailingAction::Icon { label, .. } => label.clone(),
        })
    }

    /// Runs the trailing action as a click does.
    pub fn activate_trailing(&mut self) -> bool {
        if !self.trailing_visible() || self.disabled {
            return false;
        }
        self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        match self.trailing_action.clone() {
            Some(TrailingAction::Clear) => self.clear_text(),
            Some(TrailingAction::ShowPassword) => {
                self.show_password = !self.show_password;
                true
            }
            Some(TrailingAction::Icon { .. }) => {
                if let Some(callback) = &self.hooks.on_trailing {
                    callback();
                }
                true
            }
            None => false,
        }
    }

    /// Clears the text as one undoable user edit (notifies `on_change`).
    fn clear_text(&mut self) -> bool {
        if self.value.is_empty() || self.is_readonly || self.disabled {
            return false;
        }
        self.preedit_text = None;
        let changed = self.run(EditCommand::SetText(String::new())).text_changed();
        if changed {
            self.revalidate();
            self.notify_change();
        }
        changed
    }

    /// Focus progress of the active indicator (0..=1, spring).
    pub fn indicator_progress(&self) -> f32 {
        self.indicator.value()
    }

    /// Label float progress of the label-inside layout (0..=1, spring).
    pub fn label_float_progress(&self) -> f32 {
        self.float.value()
    }

    /// Makes the field an inline line of a chips field (implies grouped).
    pub fn set_inline(&mut self, inline: bool) {
        self.inline = inline;
        if inline {
            self.grouped = true;
        }
        self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    pub(crate) fn set_grouped(&mut self, grouped: bool) {
        self.grouped = grouped;
        self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Metrics for a field used only to paint (`Md3TextArea`).
    pub fn set_metrics(&mut self, metrics: iron_engine_core::core::metrics::UiMetrics) {
        if self.metrics != metrics {
            self.metrics = metrics;
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// The Filled container with its active indicator (also the shape a
    /// group paints).
    fn filled_shape(&self) -> bool {
        self.variant == TextFieldVariant::Filled || self.grouped
    }

    /// The theme asks for the label above the field, outside its container
    /// (a Plain, grouped or inline field has no such label).
    fn label_above(&self) -> bool {
        self.metrics.anatomy().field_label == md3_design::FieldLabelMode::Above
            && !self.grouped
            && !self.inline
            && !self.plain_hint()
            && !self.label.is_empty()
    }

    /// The style of a label drawn above the field.
    fn above_label_style(&self) -> TypeStyle {
        self.metrics.type_style(TypeRole::LabelLarge)
    }

    /// Label inside the body (Filled or grouped), not above it.
    fn label_inside(&self) -> bool {
        self.filled_shape() && !self.label_above()
    }

    /// A Plain field outside a group: no label above or over the body, the
    /// label is the hint of the empty value.
    fn plain_hint(&self) -> bool {
        self.variant == TextFieldVariant::Plain && !self.grouped
    }

    /// The text shown over an empty value: the placeholder, or the label of
    /// a Plain field that has no placeholder.
    fn hint_text(&self) -> &str {
        if self.placeholder.is_empty() && self.plain_hint() {
            self.label.lines().next().unwrap_or_default()
        } else {
            &self.placeholder
        }
    }

    fn floated_target(&self) -> bool {
        self.is_focused
            || !self.value.is_empty()
            || self.preedit_text.is_some()
            || self.label.is_empty()
            || !self.label_inside()
    }

    /// Points the springs at the current state; `snap` jumps there.
    fn sync_motion(&mut self) {
        let indicator = if self.is_focused && !self.disabled && self.filled_shape() {
            1.0
        } else {
            0.0
        };
        let float = if self.floated_target() { 1.0 } else { 0.0 };
        if self.motion_ready {
            self.indicator.set_target(indicator);
            self.float.set_target(float);
        } else {
            self.indicator.snap_to(indicator);
            self.float.snap_to(float);
            self.motion_ready = true;
        }
        self.note_tick_state();
    }

    /// The field is no longer idle (caret armed, spring in
    /// motion, reactive source): marks [`Dirty::TICK`] so the scheduler and the
    /// containers that keep "idle children" re-check the answer.
    fn note_tick_state(&self) {
        if !self.tick_idle_state() {
            self.marks.flags().mark(Dirty::TICK);
        }
    }

    /// Idle: no armed caret, no spring in motion, no reactive value waiting
    /// to be applied (the binds mark the field when their source
    /// changes; a clone's binds still mark the original, so a pending value
    /// is checked here too).
    fn tick_idle_state(&self) -> bool {
        !self.blink.armed()
            && self.validation.is_idle()
            && !self.indicator.is_active()
            && !self.float.is_active()
            && self.fade.is_idle(|| self.interaction_state())
            && !self.value_bind.as_ref().is_some_and(Bind::has_pending)
            && !self.disabled_bind.as_ref().is_some_and(Bind::has_pending)
    }

    /// The value already holds `max_length` graphemes.
    fn is_full(&self) -> bool {
        self.max_length
            .is_some_and(|max| iron_engine_core::text::grapheme_count(&self.value) >= max)
    }

    /// Cuts an insertion to the room left under `max_length`.
    fn limit(&self, command: EditCommand) -> Option<EditCommand> {
        let Some(max) = self.max_length else {
            return Some(command);
        };
        let take = |text: &str, room: usize| -> String {
            iron_engine_core::text::grapheme_clusters(text)
                .into_iter()
                .take(room)
                .collect()
        };
        match command {
            EditCommand::Insert(text) => {
                let count = iron_engine_core::text::grapheme_count(&self.value);
                let room = max.saturating_sub(count - self.selected_range().len().min(count));
                let cut = take(&text, room);
                if cut.is_empty() && !text.is_empty() {
                    None
                } else {
                    Some(EditCommand::Insert(cut))
                }
            }
            EditCommand::SetText(text) => Some(EditCommand::SetText(take(&text, max))),
            other => Some(other),
        }
    }

    /// Called with the new text after every change made by the user (typing,
    /// deleting, pasting, cutting, undo/redo, assistive technology): once per
    /// change, never for programmatic or bound updates.
    pub fn with_on_change(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.hooks.on_change = Some(std::rc::Rc::new(callback));
        self
    }

    /// Called with the text when Enter is pressed (after validation).
    pub fn with_on_submit(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.hooks.on_submit = Some(std::rc::Rc::new(callback));
        self
    }

    /// Called when the focused field loses focus.
    pub fn with_on_blur(mut self, callback: impl Fn() + 'static) -> Self {
        self.hooks.on_blur = Some(std::rc::Rc::new(callback));
        self
    }

    /// Input filter applied to every edit (mask, number, allowed characters).
    /// The current text is filtered once when it is installed.
    pub fn with_input_filter(mut self, filter: InputFilter) -> Self {
        self.load_edit();
        self.edit.set_filter(Some(filter));
        self.edit.set_readonly(false);
        let layout = self.field_layout();
        let text = self.value.clone();
        if !text.is_empty() {
            let _ = self.edit.apply(EditCommand::SetText(text), &layout);
            self.edit.clear_history();
        }
        self.store_edit();
        self
    }

    /// Applies a mask (`(99) 99999-9999`, `999.999.999-99`; see
    /// [`iron_engine_core::locale::Mask`]). A pattern that does not parse leaves the
    /// field unfiltered. An empty placeholder becomes the pattern, so the
    /// expected format stays visible.
    pub fn with_mask(mut self, pattern: &str) -> Self {
        let mask = match iron_engine_core::locale::Mask::new(pattern) {
            Ok(mask) => mask,
            Err(_) => return self,
        };
        if self.placeholder.is_empty() {
            self.placeholder = pattern.to_owned();
        }
        self.with_input_filter(InputFilter::mask(mask))
    }

    /// Accepts only the characters allowed by `filter`. Regex filters
    /// are not supported yet.
    pub fn with_key_filter(mut self, filter: KeyFilter) -> Self {
        self.filter_keyboard = match filter {
            KeyFilter::Int => Some(KeyboardKind::Number),
            KeyFilter::Num => Some(KeyboardKind::Decimal),
            KeyFilter::Alpha | KeyFilter::Alphanum | KeyFilter::Chars(_) => None,
        };
        self.with_input_filter(InputFilter::chars(move |c| filter.allows(c)))
    }

    /// There is something to undo.
    pub fn can_undo(&self) -> bool {
        self.edit.can_undo()
    }

    /// There is something to redo.
    pub fn can_redo(&self) -> bool {
        self.edit.can_redo()
    }

    /// The editing core (read only; the value and caret fields mirror it).
    pub fn edit_state(&self) -> &TextEditState {
        &self.edit
    }

    /// The caret is painted now (it blinks while focused under a host).
    pub fn caret_visible(&self) -> bool {
        self.blink.visible()
    }

    /// Re-runs validation after an edit. An optional field that became empty
    /// has nothing to validate, so a previous error is cleared.
    fn revalidate(&mut self) {
        self.revalidate_on(crate::widget_kit::field_validation::ValidationTrigger::Edit);
    }

    /// [`revalidate`](Self::revalidate) at the moment `trigger`: the
    /// built-in rules, then the app's validators.
    fn revalidate_on(&mut self, trigger: crate::widget_kit::field_validation::ValidationTrigger) {
        if self.status.is_required() || !self.value.is_empty() {
            self.validate_builtin();
        } else {
            self.set_validation(ValidityState::default(), None);
        }
        self.run_validators(trigger);
    }

    /// Validates the value now (the built-in rules, then the app's
    /// validators): what a blur and a value set by assistive technology run.
    fn validate_value(&mut self, trigger: crate::widget_kit::field_validation::ValidationTrigger) {
        self.validate_builtin();
        self.run_validators(trigger);
    }

    /// Runs the app's validators over the value, after the built-in result
    /// was recorded for it.
    fn run_validators(&mut self, trigger: crate::widget_kit::field_validation::ValidationTrigger) {
        let value = std::mem::take(&mut self.value);
        let changed = self.validation.check(&value, trigger, &mut self.status);
        self.value = value;
        self.note_validators(changed);
    }

    /// Mirrors the validators' result in the validity state and marks a
    /// change.
    fn note_validators(&mut self, changed: bool) {
        self.validity.custom_error = self.validation.rejects();
        if changed {
            self.marks.mark(
                crate::widget_kit::field_validation::VALIDATION_DIRTY
                    .union(crate::widget_kit::field_status::STATUS_DIRTY),
            );
        }
    }

    /// Sends a text whose delay ended to the asynchronous validator and
    /// applies an answer that arrived (from `tick`, which calls `on_submit`
    /// for a held submit).
    fn poll_validation(&mut self) -> crate::widget_kit::field_validation::ValidationPoll {
        let poll = self.validation.poll(&mut self.status);
        self.note_validators(poll.changed);
        poll
    }

    /// Validates the value now with the built-in rules: required, e-mail,
    /// pattern.
    fn validate_builtin(&mut self) {
        if self.validate_as_email {
            self.validate_email();
        } else if self.pattern.is_some() {
            self.validate_pattern();
        } else {
            let validity = ValidityState {
                value_missing: self.status.is_required() && self.value.trim().is_empty(),
                ..Default::default()
            };
            let message = validity
                .value_missing
                .then(|| self.strings.field_required.to_owned());
            self.set_validation(validity, message);
        }
    }
    /// Sets the placeholder text.
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }
    with_cursor_builders!(
        field cursor,
        default "the text cursor; the arrow over the trailing action"
    );

    /// Sets whether the field is disabled; accepts a constant or a reactive value.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_disabled(mut self, disabled: impl Into<Prop<bool>>) -> Self {
        let (disabled, bind) = disabled.into().into_parts();
        self.disabled = disabled;
        self.disabled_bind =
            bind.map(|b| b.marking(self.marks.handle(), Dirty::LAYOUT | Dirty::PAINT));
        self.marks.flags().mark(Dirty::TICK);
        self
    }
    /// Inverse of [`with_disabled`](Self::with_disabled); accepts the same sources.
    pub fn with_enabled(self, enabled: impl Into<Prop<bool>>) -> Self {
        self.with_disabled(enabled.into().negate())
    }
    /// Sets whether the field is read-only.
    pub fn with_readonly(mut self, readonly: bool) -> Self {
        self.is_readonly = readonly;
        self
    }

    /// Initial text, or a source of text: a graph `Signal<String>` (two-way:
    /// the user's edits are written back), a `Computed`/`Prop::derived`
    /// (external changes replace the text; edits are not written back).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_value(mut self, value: impl Into<Prop<String>>) -> Self {
        let (value, bind) = value.into().into_parts();
        self.value = value;
        self.value_bind =
            bind.map(|b| b.marking(self.marks.handle(), Dirty::LAYOUT | Dirty::PAINT));
        self.cursor_pos = iron_engine_core::text::grapheme_count(&self.value);
        self.marks.flags().mark(Dirty::TICK);
        self.keep_source_secret();
        self
    }

    /// A secret field (password or sensitive) marks the signal it writes
    /// to as secret, so the text never leaves the app through a state
    /// capture ([`Signal::mark_secret`](iron_engine_core::core::graph::Signal::mark_secret)),
    /// whichever builder came first.
    fn keep_source_secret(&self) {
        if self.is_secret() {
            if let Some(bind) = &self.value_bind {
                bind.prop().mark_secret();
            }
        }
    }

    with_id_builder!();

    /// A field recreated by a rebuild with the id of the focused field
    /// takes over the focus and the caret the old instance had.
    fn adopt_rebuilt_focus(&mut self) {
        if !std::mem::replace(&mut self.fresh, false)
            || self.is_focused
            || self.disabled
            || iron_engine_core::core::interaction::focused_widget_hint() != Some(self.id)
        {
            return;
        }
        iron_engine_core::core::interaction::note_focus_adopted(self.id);
        self.is_focused = true;
        let count = iron_engine_core::text::grapheme_count(&self.value);
        if let Some(edit) = recall_caret(self.id) {
            self.cursor_pos = edit.caret.min(count);
            self.selection_anchor = edit.anchor.map(|a| a.min(count));
            self.preedit_text = edit.preedit;
        }
        self.blink.restart(self.hooks.wake.as_ref());
    }

    /// Applies pending changes of reactive properties; true when something changed.
    fn sync_props(&mut self) -> bool {
        let mut changed = Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        if changed {
            // A disabled field reports no hover and no focus.
            self.interaction.sync(self.interaction_snapshot());
        }
        changed |= self.status.sync();
        if let Some(value) = self.value_bind.as_ref().and_then(Bind::take) {
            if value != self.value {
                self.value = value;
                self.cursor_pos = self
                    .cursor_pos
                    .min(iron_engine_core::text::grapheme_count(&self.value));
                self.selection_anchor = None;
                self.preedit_text = None;
                self.revalidate_if_invalid();
                changed = true;
            }
        }
        changed
    }

    /// Writes the current text to a bound writable source.
    fn publish_value(&self) {
        if let Some(bind) = &self.value_bind {
            if bind.is_writable() {
                bind.write(self.value.clone());
            }
        }
    }

    /// Selected range of the value (empty when there is no selection).
    pub fn selected_range(&self) -> std::ops::Range<usize> {
        let count = iron_engine_core::text::grapheme_count(&self.value);
        let focus = self.cursor_pos.min(count);
        let anchor = self.selection_anchor.unwrap_or(focus).min(count);
        anchor.min(focus)..anchor.max(focus)
    }
    fn caret_at_pointer(&mut self, rect: LayoutRect, x: f32) -> usize {
        let value = self.display_value();
        let layout = TextLayout::shape(&value, self.input_style().size);
        let line = self.value_line(rect);
        let desired = x - line.text_x + line.scroll - line.shift;
        let caret = layout.hit_test_caret(desired);
        self.cursor_affinity = caret.affinity;
        caret.index
    }

    /// Selected text, or `None` for an empty selection or a password field
    /// (a password is never exposed for copying).
    pub fn selected_text(&self) -> Option<String> {
        let range = self.selected_range();
        if self.blocks_copy() || range.is_empty() {
            return None;
        }
        iron_engine_core::text::grapheme_clusters(&self.value)
            .get(range)
            .map(|clusters| clusters.concat())
    }

    /// Replaces the selection with `text`, as a paste does. Line breaks are
    /// removed (single-line field, like HTML `<input>`). Returns `false` and
    /// changes nothing when the field is disabled or read-only.
    pub fn paste_text(&mut self, text: &str) -> bool {
        if self.disabled || self.is_readonly {
            return false;
        }
        let text: String = text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
        if text.is_empty() && self.selected_range().is_empty() {
            return false;
        }
        self.preedit_text = None;
        if !self.insert_whole(text) {
            return false;
        }
        self.publish_value();
        self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        true
    }

    /// Inserts `text` as one undo step (a paste never merges with typing).
    fn insert_whole(&mut self, text: String) -> bool {
        self.load_edit();
        self.edit.clear_coalescing();
        self.store_edit();
        let edited = self.run(EditCommand::Insert(text)).text_changed();
        self.edit.clear_coalescing();
        if edited {
            self.revalidate();
            self.notify_change();
        }
        edited
    }

    /// Ctrl+C / Ctrl+X / Ctrl+V through the widget clipboard.
    /// Copy works in read-only fields; cut and paste do not. Passwords are
    /// never copied or cut, but the shortcut is swallowed so nothing else
    /// copies them either.
    fn clipboard_shortcut(&mut self, key_code: u32) -> EventResponse {
        let clipboard = crate::widget_kit::services::widget_clipboard();
        match key_code {
            vk::C | vk::X if self.blocks_copy() => EventResponse::Consumed,
            vk::C => match self.selected_text() {
                Some(text) => {
                    let _ = clipboard.set_text(&text);
                    self.sensitive.schedule_clear(text);
                    EventResponse::Consumed
                }
                None => EventResponse::Ignored,
            },
            vk::X if self.is_readonly => EventResponse::Ignored,
            vk::X => match self.selected_text() {
                // Only delete once the text is safely on the clipboard.
                Some(text) if clipboard.set_text(&text).is_ok() => {
                    if self.run(EditCommand::Cut).text_changed() {
                        self.revalidate();
                        self.notify_change();
                    }
                    EventResponse::Consumed
                }
                Some(_) => EventResponse::Consumed,
                None => EventResponse::Ignored,
            },
            vk::V if self.is_readonly => EventResponse::Ignored,
            vk::V => match clipboard.get_text() {
                Ok(text) if self.paste_text(&text) => EventResponse::Consumed,
                _ => EventResponse::Ignored,
            },
            _ => EventResponse::Ignored,
        }
    }

    /// Validates the value as an email address, updating the error state; returns `true` when valid.
    pub fn validate_email(&mut self) -> bool {
        self.validate_as_email = true;
        let (st, _) = Html5FormValidator::validate_email(&self.value, self.status.is_required());
        // The message is the localized one, whatever the validator words.
        let message = if st.valid() {
            None
        } else if st.value_missing {
            Some(self.strings.field_required.to_owned())
        } else {
            Some(self.strings.field_invalid_email.to_owned())
        };
        self.set_validation(st, message);
        self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        st.valid()
    }

    /// Validates the whole value against a regular expression, like the HTML
    /// `pattern` attribute (see [`Pattern`] for the supported syntax). The field
    /// revalidates on every edit; `message` is shown while the value does not match.
    /// An invalid pattern is returned as an error and the field is unchanged.
    /// ```
    /// use iron_controls::inputs::Md3TextField;
    ///
    /// let mut cep = Md3TextField::new("CEP").with_pattern(r"\d{5}-\d{3}", "Use 00000-000")?;
    /// cep.set_value("0131");
    /// assert!(!cep.validate_pattern());
    /// assert_eq!(cep.error(), Some("Use 00000-000"));
    /// # Ok::<(), iron_engine_core::html5::pattern::PatternError>(())
    /// ```
    pub fn with_pattern(
        mut self,
        pattern: &str,
        message: impl Into<String>,
    ) -> Result<Self, iron_engine_core::html5::pattern::PatternError> {
        self.pattern = Some((Pattern::new(pattern)?, message.into()));
        Ok(self)
    }

    /// Validates the value against the pattern of [`with_pattern`](Self::with_pattern)
    /// (and `required`), updating the error state; returns `true` when valid.
    pub fn validate_pattern(&mut self) -> bool {
        let missing = self.status.is_required() && self.value.trim().is_empty();
        let mismatch = !self.value.is_empty()
            && self
                .pattern
                .as_ref()
                .is_some_and(|(p, _)| !p.matches(&self.value));
        let validity = ValidityState {
            value_missing: missing,
            pattern_mismatch: mismatch,
            ..Default::default()
        };
        let message = if missing {
            Some(self.strings.field_required.into())
        } else if mismatch {
            self.pattern.as_ref().map(|(_, m)| m.clone())
        } else {
            None
        };
        self.set_validation(validity, message);
        self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        self.validity.valid()
    }

    /// Internal Flexbox anatomy of the input container:
    /// Row with 56dp height, 16dp horizontal padding, 12dp gap
    pub fn input_box_flex_style(&self) -> FlexDivStyle {
        FlexDivStyle::row()
            .with_width(CssValue::Dp(320.0))
            .with_height(CssValue::Dp(self.body_height()))
            .with_padding(0.0, 16.0, 0.0, 16.0)
            .with_gap(12.0)
    }

    /// Complete outer container in a column: [input_box, supporting_text_row]
    pub fn container_flex_style(&self) -> FlexDivStyle {
        if self.grouped {
            // Inside a group the field takes the room the addons leave.
            // Basis 0: the field grows into the room the addons leave.
            let mut style = FlexDivStyle::col()
                .with_flex_grow(1.0)
                .with_width(CssValue::Dp(0.0));
            style.flex_shrink = 1.0;
            style.min_width = CssValue::Dp(48.0);
            style.min_height = CssValue::Dp(self.body_height());
            return style;
        }
        let mut style = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
        self.max_width.apply(&mut style);
        style.min_height = CssValue::Dp(self.label_slot() + self.body_height());
        style.flex_shrink = 0.0;
        style
    }

    /// The label as one line in `room` dp of `style`: the whole first
    /// line, or its start and an ellipsis (empty when not even the
    /// ellipsis fits). M3 never wraps the label of a field, resting or
    /// floating.
    fn label_line(&self, style: &TypeStyle, room: f32) -> String {
        iron_engine_core::text::layout::ellipsize_weighted(
            self.shown_label().lines().next().unwrap_or_default(),
            style.size,
            style.weight,
            room,
        )
    }
    /// The floating label of the outlined variant as shown in a field
    /// `width` dp wide: one line inside the 16 dp padding of each side.
    fn floating_label_line(&self, width: f32) -> String {
        crate::widget_kit::field_notch::floating_label_line(
            &self.shown_label(),
            &self.label_style(),
            width,
        )
    }
    /// The gap the floating label cuts in the top outline of the
    /// outlined variant: 4 dp each side of the label, never past the
    /// 12 dp before each corner (the label stays inside the padding).
    /// `None` with no label (or a Filled or grouped field).
    fn outline_notch(&self, rect: LayoutRect) -> Option<(f32, f32)> {
        if self.label_inside() || self.label_above() || self.plain_hint() || self.inline {
            return None;
        }
        crate::widget_kit::field_notch::outline_notch(
            rect,
            &self.shown_label(),
            &self.label_style(),
            self.rtl,
        )
    }
    /// Room above the body for the floating label: 8 dp (scaled with the
    /// text), the label being a single line.
    fn label_slot(&self) -> f32 {
        if self.label_above() {
            return self.above_label_style().line_height
                + self.metrics.components().field.label_gap;
        }
        if self.label_inside() || self.plain_hint() {
            return 0.0;
        }
        self.metrics.text_height(8.0)
    }
    fn body_height(&self) -> f32 {
        if self.inline {
            return self.metrics.text_height(INLINE_LINE_HEIGHT);
        }
        field_body_height(self.metrics, self.label_inside())
    }
    /// Vertical centre of the input line.
    fn input_center(&self, rect: LayoutRect) -> f32 {
        let body = self.body_rect(rect);
        if self.inline {
            return body.y + body.height * 0.5;
        }
        if self.label_inside() {
            let block_top = body.y + (body.height - self.metrics.text_height(40.0)) * 0.5;
            block_top + self.metrics.text_height(16.0) + self.metrics.text_height(12.0)
        } else {
            body.y + body.height * 0.5
        }
    }
    /// The floating label has an 8dp slot; support is outside the 56dp body.
    /// Filled and grouped fields keep the label inside the body (no slot).
    pub fn body_rect(&self, rect: LayoutRect) -> LayoutRect {
        LayoutRect::new(
            rect.x,
            rect.y + self.label_slot(),
            rect.width,
            self.body_height(),
        )
    }

    /// Start padding of the text: 16 dp, 52 dp after a leading icon.
    fn leading_pad(&self) -> f32 {
        if self.inline {
            return 0.0;
        }
        if self.leading_icon.is_some() {
            52.0
        } else {
            self.metrics.components().field.horizontal_padding
        }
    }
    /// End padding: 16 dp, 52 dp when a trailing action is configured (the
    /// room stays reserved while Clear is hidden, so the text never jumps).
    fn trailing_pad(&self) -> f32 {
        if self.inline {
            return 0.0;
        }
        // An asynchronous validator keeps room for its spinner too.
        match (self.trailing_action.is_some(), self.validation.has_async()) {
            (true, true) => 52.0 + VALIDATION_SPINNER_STEP,
            (true, false) | (false, true) => 52.0,
            (false, false) => self.metrics.components().field.horizontal_padding,
        }
    }

    /// The 48 dp area of the spinner of an asynchronous validator: the
    /// trailing action's, or the one just inside it when the field has a
    /// trailing action (mirrored in RTL).
    fn spinner_area(&self, rect: LayoutRect) -> LayoutRect {
        let mut area = self.trailing_rect(rect);
        if self.trailing_action.is_some() {
            area.x += if self.rtl {
                VALIDATION_SPINNER_STEP
            } else {
                -VALIDATION_SPINNER_STEP
            };
        }
        area
    }
    fn affix_width(&self, text: &str) -> f32 {
        if text.is_empty() {
            0.0
        } else {
            TextLayout::shape(text, self.input_style().size).width + 4.0
        }
    }
    /// Prefix and suffix show while the label is floated.
    fn affixes_visible(&self) -> bool {
        !self.label_inside() || self.floated_target()
    }
    /// The left edge of a box of `width` placed at `x` (as laid out
    /// left to right) in `rect`, mirrored in RTL. In LTR it is `x` itself.
    fn mirror(&self, rect: LayoutRect, x: f32, width: f32) -> f32 {
        if self.rtl {
            rect.x + rect.width - (x - rect.x) - width
        } else {
            x
        }
    }
    /// A box laid out left to right in `rect`, mirrored in RTL.
    fn mirror_rect(&self, rect: LayoutRect, area: LayoutRect) -> LayoutRect {
        LayoutRect::new(
            self.mirror(rect, area.x, area.width),
            area.y,
            area.width,
            area.height,
        )
    }
    /// The width of `text` in the input style.
    fn input_width(&self, text: &str) -> f32 {
        TextLayout::shape(text, self.input_style().size).width
    }
    /// 48 dp target of the trailing action, centred on its 24 dp icon (at
    /// the left in RTL).
    pub fn trailing_rect(&self, rect: LayoutRect) -> LayoutRect {
        let body = self.body_rect(rect);
        let target = LayoutRect::new(
            body.x + body.width - 48.0,
            body.y + (body.height - 48.0) * 0.5,
            48.0,
            48.0,
        );
        self.mirror_rect(body, target)
    }

    fn display_value(&self) -> String {
        if self.is_password && !self.show_password {
            "•".repeat(iron_engine_core::text::grapheme_count(&self.value))
        } else {
            self.value.clone()
        }
    }

    /// The value as drawn while an input method composes in the
    /// focused field, `None` otherwise.
    fn composed_line(&self) -> Option<ComposedLine> {
        if !self.is_focused || self.disabled || self.is_readonly {
            return None;
        }
        let preedit = self.preedit_text.as_deref().filter(|p| !p.is_empty())?;
        let value = self.display_value();
        let size = self.input_style().size;
        let at = TextLayout::shape(&value, size)
            .grapheme_boundaries()
            .get(self.cursor_pos)
            .copied()
            .unwrap_or(value.len())
            .min(value.len());
        let mut cursor = self
            .preedit_cursor
            .unwrap_or(preedit.len())
            .min(preedit.len());
        while !preedit.is_char_boundary(cursor) {
            cursor -= 1;
        }
        let (before, after) = (value.get(..at)?, value.get(at..)?);
        let text = format!("{before}{preedit}{after}");
        let layout = TextLayout::shape(&text, size);
        let bounds = layout.grapheme_boundaries();
        let col = |byte: usize| bounds.partition_point(|b| *b < byte);
        let preedit_bytes = at..at + preedit.len();
        let (start, end) = (col(preedit_bytes.start), col(preedit_bytes.end));
        let x = |c: usize| layout.caret(c, self.cursor_affinity).x;
        Some(ComposedLine {
            preedit_x: x(start)..x(end),
            caret_x: x(col(at + cursor)),
            preedit: preedit_bytes,
            text,
        })
    }

    fn caret_and_scroll(&self, rect: LayoutRect) -> (f32, f32) {
        let line = self.value_line(rect);
        (line.caret_x, line.scroll)
    }

    /// Runs `f` on the value as drawn, borrowed unless it is masked.
    fn with_display_value<R>(&self, f: impl FnOnce(&str) -> R) -> R {
        if self.is_password && !self.show_password {
            f(&"•".repeat(iron_engine_core::text::grapheme_count(&self.value)))
        } else {
            f(&self.value)
        }
    }

    /// The value line, measured once for a paint (the affixes, the
    /// caret, the scroll and the composition were shaped again by every
    /// helper that needed them, about 30 text-cache lookups per paint).
    pub(crate) fn value_line(&self, rect: LayoutRect) -> ValueLine {
        let prefix = self.affix_width(&self.prefix);
        let suffix = self.affix_width(&self.suffix);
        // In RTL the room for the value starts after the trailing
        // action and the suffix (the left side).
        let text_x = if self.rtl {
            rect.x + self.trailing_pad() + suffix
        } else {
            rect.x + self.leading_pad() + prefix
        };
        let text_width =
            (rect.width - self.leading_pad() - self.trailing_pad() - prefix - suffix).max(0.0);
        // While composing, the caret is the composition's own and
        // the composition widens the line it scrolls.
        let composed = self.composed_line();
        let x = match &composed {
            Some(line) => line.caret_x,
            None => self.with_display_value(|value| {
                TextLayout::shape(value, self.input_style().size)
                    .caret(self.cursor_pos, self.cursor_affinity)
                    .x
            }),
        };
        let mut scroll = if self.is_focused {
            (x - (text_width - 4.0).max(0.0)).max(0.0)
        } else {
            0.0
        };
        // In RTL a value that fits ends at the start (right) edge,
        // with room for the caret; a longer one scrolls as in LTR.
        let mut shift = 0.0;
        if self.rtl {
            let width = match &composed {
                Some(line) => self.input_width(&line.text),
                None => self.with_display_value(|value| self.input_width(value)),
            };
            let room = text_width - width - 2.0;
            if room >= 0.0 {
                scroll = 0.0;
                shift = room;
            }
        }
        ValueLine {
            text_x,
            text_width,
            scroll,
            caret_x: text_x + x - scroll + shift,
            shift,
            composed,
        }
    }

    /// The clip of the value text on `line` (see `content_clip`).
    pub(crate) fn line_clip(&self, line: &ValueLine, center: f32, clip: LayoutRect) -> LayoutRect {
        let height = self.metrics.text_height(24.0) + 8.0;
        clip.intersect(LayoutRect::new(
            line.text_x,
            center - height * 0.5,
            line.text_width,
            height,
        ))
    }

    /// The border color the theme gives the idle field (the slot's), for a
    /// body `height` dp tall; transparent when the slot has no border.
    pub fn idle_border(&self, theme: &ThemeManager, height: f32) -> Argb {
        crate::widget_kit::style::resolve(theme, self.shape_slot(), &self.style, height)
            .border
            .map_or(Argb::TRANSPARENT, |b| b.0)
    }

    /// Resolves the border color for the current state using scheme `s`;
    /// `idle` is the color at rest (see [`Self::idle_border`]).
    pub fn resolve_border_color(&self, s: &DynamicScheme, idle: Argb) -> Argb {
        if self.disabled {
            s.on_surface.with_alpha(97)
        } else if self.status.is_invalid() {
            s.error
        } else if self.is_focused {
            s.primary
        } else {
            idle
        }
    }

    /// Colour of the label, resting or floating, in both variants:
    /// `on-surface-variant` at rest (Material 3), as text needs 4.5:1. The
    /// outlined label used to take the border colour (`outline`, made for
    /// 3:1 marks): 4.26:1 on the surface, below the WCAG minimum for text.
    pub fn resolve_label_color(&self, s: &DynamicScheme) -> Argb {
        if self.disabled {
            s.on_surface.with_alpha(97)
        } else if self.status.is_invalid() {
            s.error
        } else if self.is_focused {
            s.primary
        } else {
            s.on_surface_variant
        }
    }

    /// Colour of the Filled active indicator (and of a Filled group's).
    pub fn resolve_indicator_color(&self, s: &DynamicScheme) -> Argb {
        if self.disabled {
            s.on_surface.with_alpha(97)
        } else if self.status.is_invalid() {
            s.error
        } else if self.is_focused {
            s.primary
        } else {
            s.on_surface_variant
        }
    }

    /// Corner radii `[tl, tr, br, bl]` of the field container: all four for
    /// Outlined, only the top ones for Filled. Shared by paint and focus ring.
    pub(crate) fn shape_slot(&self) -> md3_design::app_style::StyleSlot {
        match self.variant {
            TextFieldVariant::Outlined => md3_design::app_style::StyleSlot::TextField,
            TextFieldVariant::Filled => md3_design::app_style::StyleSlot::TextFieldFilled,
            // Only the corner radii of the focus ring come from the slot.
            TextFieldVariant::Plain => md3_design::app_style::StyleSlot::TextField,
        }
    }

    /// Color of the typed value: `on_surface`, or what reads over the fill
    /// when the theme or the instance moved it.
    fn field_ink(&self, theme: &ThemeManager, rect: LayoutRect) -> Argb {
        let body = self.body_rect(rect);
        let r =
            crate::widget_kit::style::resolve(theme, self.shape_slot(), &self.style, body.height);
        if crate::widget_kit::style::moved(theme, self.shape_slot(), &r).fill {
            r.on_fill
        } else {
            theme.scheme().on_surface
        }
    }

    /// Focus ring that follows the painted shape of the field.
    pub fn focus_ring_in(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        crate::widget_kit::style::focus_ring(theme, rect, self.shape_slot(), &self.style)
    }

    /// Paints the shape of a field: the outline (with the notch when given)
    /// or the Filled container and its active indicator. An
    /// [`Md3InputGroup`] paints its shared shape with it.
    pub fn paint_shape(
        &self,
        body: LayoutRect,
        notch: Option<(f32, f32)>,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let focus = theme.focus_indicator();
        let focused = self.is_focused && !self.disabled;
        let r =
            crate::widget_kit::style::resolve(theme, self.shape_slot(), &self.style, body.height);
        let base_w = r.border.map_or(0.0, |b| b.1);
        let mix = self.state_mix(theme, body.height);
        match self.variant {
            // Nothing is painted: the box around the field has the frame.
            TextFieldVariant::Plain => {}
            TextFieldVariant::Outlined => {
                let idle = r.border.map_or(Argb::TRANSPARENT, |b| b.0);
                // The theme may ask for an accent line along the bottom
                // edge in place of a thicker outline.
                let bottom_line =
                    focused && theme.anatomy().field_focus == md3_design::FocusEdge::BottomLine;
                let mut border_col = self.resolve_border_color(s, idle);
                if focused && !bottom_line {
                    border_col = focus.color(border_col);
                }
                let mut border_w = if bottom_line {
                    base_w
                } else if focused {
                    focus.width
                } else if self.is_focused {
                    base_w * 2.0
                } else {
                    base_w
                };
                // A state patch goes over what the field paints for its
                // state: its border replaces the color and the width.
                let mut r = r;
                if !mix.is_empty() {
                    r.border = Some((border_col, border_w));
                    mix.apply(&mut r);
                    (border_col, border_w) = r.border.unwrap_or((Argb::TRANSPARENT, 0.0));
                }
                let (notch_start, notch_end) = notch.unwrap_or((0.0, 0.0));
                // The slot's fill, material and elevation paint too (an
                // Outlined field is transparent unless the theme or the
                // instance says otherwise); the border follows the state.
                let mut instance =
                    crate::widget_kit::style::paint_surface(theme, &r, body, clip, 1.0);
                instance.border_color = border_col.to_linear_f32_rgba();
                instance.notch_data = [notch_start, notch_end, border_w, 0.0];
                instances.push(instance);
                if bottom_line {
                    // The shape of the field again, filled with the accent
                    // and clipped to its last dp: the line follows the
                    // bottom corners.
                    let height = focus.width.max(2.0);
                    let strip =
                        LayoutRect::new(body.x, body.y + body.height - height, body.width, height);
                    let mut line = instance;
                    line.bg_color = focus
                        .color(self.resolve_indicator_color(s))
                        .to_linear_f32_rgba();
                    line.border_color = [0.0; 4];
                    line.notch_data = [0.0; 4];
                    line.shadow_data = [0.0; 4];
                    line.shadow_key = [0.0; 4];
                    line.clip_bounds = clip.intersect(strip).to_array();
                    instances.push(line);
                }
            }
            TextFieldVariant::Filled => {
                let container = if self.disabled {
                    s.on_surface.with_alpha(10)
                } else {
                    r.fill
                };
                // The slot paints the container: fill, border, material and
                // elevation of the theme and the instance.
                let mut surface = r;
                surface.fill = container;
                mix.apply(&mut surface);
                instances.push(crate::widget_kit::style::paint_surface(
                    theme, &surface, body, clip, 1.0,
                ));
                // MD3: 1 dp at rest, 2 dp focused (3 dp under high contrast);
                // the thickness follows the spring, the colour the state.
                let full = focus.width.max(2.0);
                let height = 1.0 + (full - 1.0) * self.indicator.value().clamp(0.0, 1.5);
                let mut color = self.resolve_indicator_color(s);
                if focused {
                    color = focus.color(color);
                }
                instances.push(GpuPrimitiveInstance {
                    bounds: [body.x, body.y + body.height - height, body.width, height],
                    clip_bounds: clip.to_array(),
                    bg_color: color.to_linear_f32_rgba(),
                    ..Default::default()
                });
            }
        }
    }

    /// The label as drawn, always one line cut with an ellipsis: inside
    /// the body (moving and scaling with the float spring), or floating
    /// over the top outline.
    fn drawn_label(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        s: &DynamicScheme,
    ) -> Vec<crate::search_highlight::DrawnLine> {
        use crate::search_highlight::DrawnLine;
        if self.label.is_empty() || self.inline || self.plain_hint() {
            return Vec::new();
        }
        // One line, cut with an ellipsis: the bytes of the label it shows.
        let label = self.shown_label();
        let shown = |text: &str| 0..crate::search_highlight::visible_len(&label, text);
        let body = self.body_rect(rect);
        if self.label_above() {
            // One line over the field, starting at its edge.
            let style = self.above_label_style();
            let text = iron_engine_core::text::layout::ellipsize_weighted(
                label.lines().next().unwrap_or_default(),
                style.size,
                style.weight,
                rect.width,
            );
            if text.is_empty() {
                return Vec::new();
            }
            let slot = LayoutRect::new(rect.x, rect.y, rect.width, self.label_slot());
            return vec![DrawnLine {
                x: self.start_x(rect, 0.0, &text, &style),
                range: shown(&text),
                baseline: style.centered_baseline(rect.y, style.line_height),
                text,
                style,
                color: self.resolve_label_color(s).to_linear_f32_rgba(),
                clip: clip.intersect(slot).to_array(),
            }];
        }
        if self.label_inside() {
            // Resting: BodyLarge centred in the body; floated: BodySmall
            // at the top of the text block. The spring moves the baseline
            // and the size together.
            let p = self.float.value().clamp(0.0, 1.0);
            let small = self.label_style();
            let large = self.input_style();
            let size = large.size as f32 + (small.size as f32 - large.size as f32) * p;
            let style = if p >= 0.5 { small } else { large };
            let style = TypeStyle {
                size: size.round().max(1.0) as u32,
                ..style
            };
            let rest = body.y + body.height * 0.5 + large.size as f32 * 0.4;
            let block_top = body.y + (body.height - self.metrics.text_height(40.0)) * 0.5;
            let up = block_top + self.metrics.text_height(12.0);
            let color = self.resolve_label_color(s);
            let x = rect.x + self.leading_pad();
            let room = LayoutRect::new(
                x,
                body.y,
                (rect.x + rect.width - self.trailing_pad() - x).max(0.0),
                body.height,
            );
            let text = self.label_line(&style, room.width);
            let range = shown(&text);
            // From the start (right) edge in RTL.
            let x = if self.rtl {
                let width = TextLayout::shape_styled(&text, &style).width;
                self.mirror(rect, x, width)
            } else {
                x
            };
            return vec![DrawnLine {
                text,
                range,
                x,
                baseline: rest + (up - rest) * p,
                style,
                color: color.to_linear_f32_rgba(),
                clip: clip.intersect(self.mirror_rect(rect, room)).to_array(),
            }];
        }
        let color = self.resolve_label_color(s).to_linear_f32_rgba();
        let clip = clip
            .intersect(LayoutRect::new(
                rect.x + 12.0,
                rect.y,
                (rect.width - 24.0).max(0.0),
                self.label_slot() + self.metrics.text_height(12.0),
            ))
            .to_array();
        let style = self.label_style();
        let text = self.floating_label_line(rect.width);
        if text.is_empty() {
            return Vec::new();
        }
        vec![DrawnLine {
            x: self.start_x(rect, 16.0, &text, &style),
            range: shown(&text),
            text,
            baseline: rect.y + self.metrics.text_height(12.0),
            style,
            color,
            clip,
        }]
    }

    /// The x of a line of `text` that starts `inset` from the start
    /// edge of `rect`: the left edge in LTR, the right one in RTL.
    fn start_x(&self, rect: LayoutRect, inset: f32, text: &str, style: &TypeStyle) -> f32 {
        if self.rtl {
            let width = TextLayout::shape_styled(text, style).width;
            self.mirror(rect, rect.x + inset, width)
        } else {
            rect.x + inset
        }
    }

    /// The supporting text as drawn (not an error, which is never marked),
    /// with the row's top at `top`.
    fn drawn_support(
        &self,
        rect: LayoutRect,
        top: f32,
        clip: LayoutRect,
        s: &DynamicScheme,
    ) -> Vec<crate::search_highlight::DrawnLine> {
        let Some(text) = self.support_text() else {
            return Vec::new();
        };
        use crate::widget_kit::field_status::{place_support_lines, support_color, SupportLine};
        let style = self.supporting_style();
        let reserved = self.max_length.map_or(0.0, |max| {
            TextLayout::shape(&format!("{max}/{max}"), style.size).width + 16.0
        });
        let color = support_color(s, self.status.is_invalid(), self.disabled).to_linear_f32_rgba();
        let clip = clip.intersect(rect).to_array();
        let line = SupportLine {
            text,
            invalid: self.status.is_invalid(),
            disabled: self.disabled,
            rtl: self.rtl,
            reserved,
            inset: crate::widget_kit::field_status::SUPPORT_INSET,
        };
        place_support_lines(self.metrics, &line, rect, top)
            .into_iter()
            .map(|placed| crate::search_highlight::DrawnLine {
                x: placed.x,
                text: placed.text,
                range: placed.range,
                baseline: placed.baseline,
                style,
                color,
                clip,
            })
            .collect()
    }

    /// Search matches of the supporting text (none while an error shows).
    fn support_marks(&self) -> Vec<std::ops::Range<usize>> {
        match (self.status.error(), self.support_text()) {
            (None, Some(text)) => self.search_marks(text),
            _ => Vec::new(),
        }
    }

    /// Boxes behind the search matches of the label and, when the field
    /// paints its own support row, of the supporting text.
    fn push_search_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if self.search.is_none() {
            return;
        }
        let s = theme.scheme();
        let (background, _) = crate::search_highlight::mark_colors(theme);
        let marks = self.search_marks(&self.label);
        for line in self.drawn_label(rect, clip, s) {
            line.push_boxes(out, &marks, background);
        }
        if !self.grouped {
            let body = self.body_rect(rect);
            let marks = self.support_marks();
            for line in self.drawn_support(rect, body.y + body.height, clip, s) {
                line.push_boxes(out, &marks, background);
            }
        }
    }

    /// Paints the supporting row (supporting or error text and the counter)
    /// with its top at `top`.
    pub fn paint_support(
        &self,
        rect: LayoutRect,
        top: f32,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let style = self.supporting_style();
        let line_h = self.metrics.text_height(16.0);
        let counter = self.counter_text();
        let counter_w = counter
            .as_ref()
            .map_or(0.0, |c| TextLayout::shape(c, style.size).width);
        let support_area = clip.intersect(rect);
        // Supporting or error text; the search matches of a supporting
        // text as runs of their own.
        let marks = self.support_marks();
        let (_, marked) = crate::search_highlight::mark_colors(theme);
        for line in self.drawn_support(rect, top, clip, s) {
            line.push_text(text_commands, &marks, marked);
        }
        {}
        if let Some(counter) = counter {
            let color = if self.disabled {
                s.on_surface.with_alpha(97)
            } else {
                s.on_surface_variant
            };
            text_commands.push(iron_engine_core::core::widget::TextDrawCommand::styled(
                counter,
                // At the end edge (the left in RTL).
                self.mirror(rect, rect.x + rect.width - 16.0 - counter_w, counter_w),
                top + line_h,
                &style,
                color.to_linear_f32_rgba(),
                support_area.to_array(),
            ));
        }
    }

    /// Paints the label, value, placeholder, affixes, icons and IME text of
    /// the body (everything but the shape and the support row).
    fn paint_body_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        use iron_engine_core::core::widget::TextDrawCommand;
        let s = theme.scheme();
        // The value line, its centre and baseline measured once.
        let line = self.value_line(rect);
        let center = self.input_center(rect);
        let baseline = center + self.input_style().size as f32 * 0.4;
        let content_clip = self.line_clip(&line, center, clip).to_array();
        let body = self.body_rect(rect);
        let icon_y = body.y + (body.height - 24.0) * 0.5;
        let muted = if self.disabled {
            s.on_surface.with_alpha(97)
        } else {
            s.on_surface_variant
        };

        // An inline line shows no label (the chips field labels the
        // group). The search matches of the label as runs of their own.
        let marks = self.search_marks(&self.label);
        let (_, marked) = crate::search_highlight::mark_colors(theme);
        for line in self.drawn_label(rect, clip, s) {
            line.push_text(text_commands, &marks, marked);
        }

        // Placeholder shown when empty (in the inner label, only while floating).
        let hint = self.hint_text();
        if self.value.is_empty() && !hint.is_empty() && self.floated_target() {
            // From the start (right) edge of the value's room in RTL.
            let x = if self.rtl {
                line.text_x + line.text_width - self.input_width(hint)
            } else {
                line.text_x
            };
            text_commands.push(TextDrawCommand::styled(
                hint.to_owned(),
                x,
                baseline,
                &self.input_style(),
                s.on_surface_variant.to_linear_f32_rgba(),
                content_clip,
            ));
        }

        if self.affixes_visible() {
            let affix_clip = clip.intersect(body).to_array();
            // The affix widths keep a 4 dp gap toward the value.
            if !self.prefix.is_empty() {
                let width = self.affix_width(&self.prefix) - 4.0;
                text_commands.push(TextDrawCommand::styled(
                    self.prefix.clone(),
                    self.mirror(rect, rect.x + self.leading_pad(), width),
                    baseline,
                    &self.input_style(),
                    muted.to_linear_f32_rgba(),
                    affix_clip,
                ));
            }
            if !self.suffix.is_empty() {
                let width = self.affix_width(&self.suffix) - 4.0;
                text_commands.push(TextDrawCommand::styled(
                    self.suffix.clone(),
                    self.mirror(
                        rect,
                        rect.x + rect.width - self.trailing_pad() - self.affix_width(&self.suffix)
                            + 4.0,
                        width,
                    ),
                    baseline,
                    &self.input_style(),
                    muted.to_linear_f32_rgba(),
                    affix_clip,
                ));
            }
        }

        // Typed value
        let ink = self.field_ink(theme, rect);
        let value_color = self
            .state_mix(theme, body.height)
            .content(if self.disabled {
                s.on_surface.with_alpha(97)
            } else {
                ink
            })
            .to_linear_f32_rgba();
        let origin = line.origin();
        if let Some(composed) = &line.composed {
            // The composition at the caret, in the primary color,
            // and the rest of the value after it.
            let runs = [
                (0..composed.preedit.start, 0.0, value_color),
                (
                    composed.preedit.clone(),
                    composed.preedit_x.start,
                    s.primary.to_linear_f32_rgba(),
                ),
                (
                    composed.preedit.end..composed.text.len(),
                    composed.preedit_x.end,
                    value_color,
                ),
            ];
            for (bytes, dx, color) in runs {
                let Some(run) = composed.text.get(bytes).filter(|run| !run.is_empty()) else {
                    continue;
                };
                text_commands.push(TextDrawCommand::styled(
                    run.to_owned(),
                    origin + dx,
                    baseline,
                    &self.input_style(),
                    color,
                    content_clip,
                ));
            }
        } else if !self.value.is_empty() {
            text_commands.push(TextDrawCommand::styled(
                self.display_value(),
                origin,
                baseline,
                &self.input_style(),
                value_color,
                content_clip,
            ));
        }

        let icon_clip = clip.intersect(body).to_array();
        if let Some(icon) = self.leading_icon {
            text_commands.push(TextDrawCommand::icon(
                icon,
                self.mirror(rect, rect.x + 12.0, 24.0),
                icon_y,
                24,
                muted.to_linear_f32_rgba(),
                icon_clip,
            ));
        }
        if self.trailing_visible() {
            let icon = match &self.trailing_action {
                Some(TrailingAction::Clear) => md3_icons::Md3IconPaths::CLOSE,
                Some(TrailingAction::ShowPassword) if self.show_password => {
                    md3_icons::Md3IconPaths::VISIBILITY_OFF
                }
                Some(TrailingAction::ShowPassword) => md3_icons::Md3IconPaths::VISIBILITY,
                Some(TrailingAction::Icon { icon, .. }) => icon,
                None => "",
            };
            let color = if !self.disabled && self.status.is_invalid() {
                s.error
            } else {
                muted
            };
            text_commands.push(TextDrawCommand::icon(
                icon,
                self.mirror(rect, rect.x + rect.width - 36.0, 24.0),
                icon_y,
                24,
                color.to_linear_f32_rgba(),
                icon_clip,
            ));
        }
    }
}

/// The plumbing a sibling component drives on a wrapped text field (a text
/// area shows its status through one, a number field takes Enter itself),
/// kept out of the field's app-facing methods.
impl crate::widget_kit::field_validation::ValidatedField for Md3TextField {
    fn status_mut(&mut self) -> &mut crate::widget_kit::field_status::FieldStatus {
        self.marks
            .mark(crate::widget_kit::field_status::STATUS_DIRTY);
        &mut self.status
    }

    fn run_validation(&mut self, trigger: crate::widget_kit::field_validation::ValidationTrigger) {
        self.revalidate_on(trigger);
    }

    fn validation(&self) -> &crate::widget_kit::field_validation::FieldValidation {
        &self.validation
    }

    fn validation_spinner_area(&self, rect: LayoutRect) -> LayoutRect {
        self.spinner_area(rect)
    }
}
