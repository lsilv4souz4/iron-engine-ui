//! # Multi-value field
//!
//! [`Md3ChipsField`]: removable input chips followed by the typing text,
//! inside a single Outlined or Filled outline that grows in
//! height when the chips wrap onto another line.
//!
//! - Enter creates a chip with the trimmed text; the separator (comma by default)
//!   does too. Empty text, a duplicate (without `with_allow_duplicates`) or above
//!   `with_max_items` creates no chip; the typed text stays in the field.
//! - Pasting with separators creates several chips ("a, b, c" gives three).
//! - Backspace with empty text focuses the last chip. Within the chips,
//!   Left/Right move between them and back to the text; Backspace or Delete
//!   remove the focused chip and focus goes to the next chip, the previous one or the
//!   text, in this order.
//! - Clicking the × of a chip, or the item's accessible action, removes the chip.
//! - Accessibility: group with the label; each chip is a list item
//!   "value, removable" with an activate action that removes; the text is a field.
//! - Validators (`with_validator`, `with_async_validator`) judge the typed
//!   entry (the trimmed text not yet a chip): an entry they reject stays
//!   typed, with their message. Enter waits for the asynchronous answer and
//!   makes the chip when it accepts; the pieces a separator or a paste
//!   splits off are judged by the synchronous validators only.
//! - Zero work at rest: with no chips animating, `tick()` is `false`.

use iron_controls::widget_kit::expressive_support::{baseline_offset, styled_text_width};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    tick_child, EventResponse, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::inputs::{field_body_height, Md3TextField, TextFieldVariant};
use super::selection::Md3Chip;

const BACKSPACE: u32 = 8;
const ENTER: u32 = 13;
const LEFT: u32 = 37;
const RIGHT: u32 = 39;
const DELETE: u32 = 46;
const KEY_V: u32 = vk::V;

type ChangeCallback = iron_controls::widget_kit::callback::Callback<dyn Fn(&[String])>;
type HostWake = std::sync::Arc<dyn Fn() + Send + Sync>;

/// Where the keyboard is inside the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Input,
    Chip(WidgetId),
}

/// Input chip of the field: a [`Md3Chip`] that reports its removal request
/// to the field. It publishes no node of its own; the field publishes a
/// list item per chip.
#[derive(Debug)]
struct ChipItem {
    chip: Md3Chip,
    pending: Rc<RefCell<Vec<WidgetId>>>,
    /// The label never changes after mount and every state
    /// change arrives as an event (marked), so the chip settles clean.
    retained: Retained,
}

impl ChipItem {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(label: &str, pending: Rc<RefCell<Vec<WidgetId>>>) -> Self {
        let chip = Md3Chip::input(label);
        let (id, queue) = (chip.id, pending.clone());
        let chip = chip.with_on_remove(move || {
            iron_engine_core::core::reentrancy::with_mut(&queue, "chips_field.remove", |q| {
                q.push(id)
            });
        });
        Self {
            chip,
            pending,
            retained: Retained::new(),
        }
    }
}

/// The inline [`Md3TextField`] of the field, retained from the
/// outside. The text field has no dirty marks of its own, so this slot marks
/// itself on every way the field reaches it (events, ticks that move,
/// [`Md3ChipsField`]'s mutable access) and recalls its node otherwise.
#[derive(Debug)]
struct InlineInput {
    field: Md3TextField,
    retained: Retained,
}

impl InlineInput {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(field: Md3TextField) -> Self {
        Self {
            field,
            retained: Retained::new(),
        }
    }
}

impl Widget for InlineInput {
    fn id(&self) -> WidgetId {
        self.field.id
    }
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        self.field.cursor_at(point, rect)
    }

    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }

    /// The field decides (a focused field blinks its caret through a
    /// timer it arms; its springs and binds are its own), now that it is
    /// ticked through the scheduler and settles.
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && self.field.tick_idle()
    }

    fn is_focusable(&self) -> bool {
        self.field.is_focusable()
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        self.field.focus_ring(rect, theme)
    }

    fn ime_caret_area(&self, rect: LayoutRect) -> Option<LayoutRect> {
        self.field.ime_caret_area(rect)
    }

    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        self.field.text_input_traits()
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // Everything the text field's layout reads changes through a marked
        // path; `recall` also compares `ctx`.
        let style = FlexDivStyle::default();
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = self.field.laid_out(engine, ctx);
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.field.render(rect, clip, theme, instances);
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        self.field.render_text(rect, clip, theme, text_commands);
    }

    fn set_wakeup_notifier(&mut self, wake: HostWake) {
        self.field.set_wakeup_notifier(wake);
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.field.set_reduced_motion(reduced);
        self.retained.mark(Dirty::PAINT);
    }

    /// Caret and springs only repaint (the scheduler marks the paint).
    fn tick(&mut self, dt: f32) -> bool {
        iron_engine_core::core::widget::tick_child(&mut self.field, dt)
    }

    /// Typing can resize the input, so an answered event marks
    /// everything; an ignored one (a pointer move) marks nothing.
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let hovered = self.field.is_hovered();
        let response = self.field.handle_event(event, rect);
        if response != EventResponse::Ignored {
            self.retained.mark(Dirty::ALL);
        } else if self.field.is_hovered() != hovered && self.field.has_state_style() {
            // A hover that starts a state style: the field ticks and the
            // shape it paints for the chips field repaints.
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        self.field.accessibility_node(rect)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        self.field.virtual_accessibility_nodes(rect)
    }
}

impl Widget for ChipItem {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.chip.id
    }
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        self.chip.cursor_at(point, rect)
    }

    fn is_focusable(&self) -> bool {
        self.chip.is_focusable()
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        self.chip.focus_ring(rect, theme)
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The chip's node reads its style, label and the metrics (in `ctx`).
        let style = self.chip.flex_style();
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = self.chip.laid_out(engine, ctx);
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.chip.render(rect, clip, theme, instances);
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        self.chip.render_text(rect, clip, theme, text_commands);
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.chip.set_reduced_motion(reduced);
        self.retained.mark(Dirty::PAINT);
    }

    fn tick(&mut self, dt: f32) -> bool {
        iron_engine_core::core::widget::tick_child(&mut self.chip, dt)
    }

    /// Only an answered event marks (a removal request reaches the
    /// field through its `tick`); an ignored one (a pointer move that
    /// changes no hover) marks nothing.
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if let DomEventKind::AccessibilityItem {
            target,
            activate: true,
        } = event.kind
        {
            if target == self.id() {
                self.pending.borrow_mut().push(target);
                self.retained.mark(Dirty::ALL);
                return EventResponse::Consumed;
            }
        }
        let response = self.chip.handle_event(event, rect);
        if response != EventResponse::Ignored {
            self.retained.mark(Dirty::ALL);
        }
        response
    }

    fn accessibility_node(&self, _rect: LayoutRect) -> Option<AccessibleNode> {
        None
    }
}

/// MD3 multi-value field.
///
/// ```
/// use iron_components::widgets::Md3ChipsField;
/// let mut recipients = Md3ChipsField::new("Recipients")
///     .with_values(vec!["ana@example.com".to_owned()])
///     .with_max_items(5);
/// assert_eq!(recipients.values(), &["ana@example.com".to_owned()]);
/// ```
pub struct Md3ChipsField {
    id: WidgetId,
    label: String,
    values: Vec<String>,
    /// One [`ChipItem`] per value, then the inline [`Md3TextField`].
    children: Vec<Box<dyn Widget>>,
    /// Removal requests raised by chips (close icon, list action).
    pending: Rc<RefCell<Vec<WidgetId>>>,
    separators: Vec<char>,
    max_items: Option<usize>,
    allow_duplicates: bool,
    variant: TextFieldVariant,
    max_width: iron_engine_core::css::MaxWidth,
    /// Keyboard slot inside the field; `None` while the field is not focused.
    focus: Option<Slot>,
    /// Boxes of the children from the last frame (for hit-free keyboard use).
    child_rects: Vec<LayoutRect>,
    metrics: UiMetrics,
    /// Text direction of the last layout. In RTL the chips run from
    /// the right (the layout engine wraps the row from there), the label
    /// is right-aligned and the horizontal arrows swap.
    rtl: bool,
    retained: iron_engine_core::core::dirty::RetainedContainer,
    on_change: ChangeCallback,
    values_bind: Option<Bind<Vec<String>>>,
    /// Disabled: ignores keyboard, pointer and chip removal.
    disabled: bool,
    disabled_bind: Option<Bind<bool>>,
    strings: &'static UiStrings,
    /// The error, the required flag and the supporting text (a line under
    /// the field's shape).
    status: iron_controls::widget_kit::field_status::FieldStatus,
    /// The app's validators of the typed entry and their runs.
    validation: iron_controls::widget_kit::field_validation::FieldValidation,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)), given
    /// to the inline input.
    autofocus: iron_controls::widget_kit::autofocus::Autofocus,
}

impl std::fmt::Debug for Md3ChipsField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3ChipsField")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("values", &self.values)
            .field("focus", &self.focus)
            .finish_non_exhaustive()
    }
}

impl Md3ChipsField {
    /// Empty field with the Outlined shape, separator `,` and no limit.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>) -> Self {
        let label = label.into();
        let mut input = Md3TextField::new(label.clone());
        input.set_inline(true);
        Self {
            id: WidgetId::next(),
            label,
            values: Vec::new(),
            children: vec![Box::new(InlineInput::new(input))],
            pending: Rc::new(RefCell::new(Vec::new())),
            separators: vec![','],
            max_items: None,
            allow_duplicates: false,
            variant: TextFieldVariant::Outlined,
            max_width: iron_engine_core::css::MaxWidth::dp(480.0),
            focus: None,
            child_rects: Vec::new(),
            metrics: UiMetrics::default(),
            rtl: false,
            retained: iron_engine_core::core::dirty::RetainedContainer::new(),
            on_change: ChangeCallback::none(),
            values_bind: None,
            disabled: false,
            disabled_bind: None,
            strings: UiStrings::of(Locale::default()),
            status: iron_controls::widget_kit::field_status::FieldStatus::new(),
            validation: iron_controls::widget_kit::field_validation::FieldValidation::new(),
            autofocus: iron_controls::widget_kit::autofocus::Autofocus::NONE,
        }
    }

    // The inline input takes the initial focus. It lives among the chips as
    // a `dyn Widget`, so the field keeps the request and names the input as
    // its target.
    iron_controls::autofocus!(builders field autofocus);

    /// The id of the inline input, where the text is typed (the field's own
    /// id if it is missing).
    fn input_id(&self) -> WidgetId {
        self.input_ref().map_or(self.id, |input| input.id)
    }

    iron_controls::field_status_builders!(field status, flags |this| this.retained.flags().clone());
    // The validators judge the typed entry (see the module).
    iron_controls::field_status_builders!(
        validators field validation, flags |this| this.retained.flags().clone()
    );
    // The traits of the inline input, where the text is typed.
    iron_controls::text_input_builders!(
        get | this | this.inline_overrides(),
        set | this,
        value | this.set_inline_overrides(value)
    );

    fn inline_overrides(&self) -> iron_controls::widget_kit::text_input::TextInputOverrides {
        self.input_ref()
            .map(Md3TextField::text_input_overrides)
            .unwrap_or_default()
    }

    fn set_inline_overrides(
        &mut self,
        overrides: iron_controls::widget_kit::text_input::TextInputOverrides,
    ) {
        if let Some(input) = self.input_mut() {
            input.set_text_input_overrides(overrides);
        }
    }

    /// Height of the line of the error or supporting text under the shape.
    fn support_height(&self, width: f32) -> f32 {
        if self.status.is_empty() {
            return 0.0;
        }
        self.status.row_height(self.metrics, width)
    }

    /// The width the support line wraps at before the layout gives one: the
    /// field's maximum width.
    fn support_wrap_width(&self) -> f32 {
        self.max_width.get().unwrap_or(480.0)
    }

    /// The inline input paints the one shape of the field: it shows the
    /// error colors while the field is invalid (with no line of its own).
    fn push_status(&mut self) {
        let invalid = self.status.is_invalid();
        // Read first: reaching the input to write marks it.
        if self
            .input_ref()
            .is_some_and(|input| input.is_invalid() != invalid)
        {
            if let Some(input) = self.input_mut() {
                input.set_error(invalid.then(String::new));
            }
        }
    }

    /// An edit (of the typed text or of the chips) re-checks an error that
    /// is showing, and runs the validators again once they ran.
    fn recheck(&mut self, text_before: &str, count_before: usize) {
        if self.input_text() == text_before && self.values.len() == count_before {
            return;
        }
        if self.status.validation_error().is_some() || self.validation.is_armed() {
            self.validate(iron_controls::widget_kit::field_validation::ValidationTrigger::Edit);
        }
    }

    /// The field's validation at the moment `trigger`: the required check,
    /// then the app's validators over the typed entry.
    fn validate(
        &mut self,
        trigger: iron_controls::widget_kit::field_validation::ValidationTrigger,
    ) {
        self.check_required();
        if !self.validation.is_set() {
            return;
        }
        let entry = self.input_text().trim().to_owned();
        if self.validation.check(&entry, trigger, &mut self.status) {
            self.retained.mark(
                iron_controls::widget_kit::field_status::STATUS_DIRTY
                    .union(iron_controls::widget_kit::field_validation::VALIDATION_DIRTY),
            );
        }
    }

    /// The spinner of an asynchronous validator: at the end of the typed
    /// text (its start in RTL).
    fn spinner_slot(&self) -> LayoutRect {
        let input = self.rect_of(self.values.len());
        let x = if self.rtl {
            input.x
        } else {
            input.x + input.width - 48.0
        };
        iron_controls::widget_kit::field_validation::spinner_slot(LayoutRect::new(
            x,
            input.y + (input.height - 48.0) * 0.5,
            48.0,
            48.0,
        ))
    }

    /// The required check: a required field with no value gets the
    /// localized error; one with a value has it cleared.
    fn check_required(&mut self) {
        let filled = !self.values.is_empty() || !self.input_text().trim().is_empty();
        if self.status.check_required(filled, self.strings) {
            self.retained
                .mark(iron_controls::widget_kit::field_status::STATUS_DIRTY);
        }
    }

    /// Fixes the widget id (for example `WidgetId::from_key("tags")`), so a
    /// rebuilt tree keeps focus, capture and animations. The inline input
    /// that takes the typing gets an id derived from it, so its focus
    /// survives a rebuild too.
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.id = id;
        let input_id = WidgetId::from_key((id.0, "chips-field-input"));
        for child in &mut self.children {
            if let Some(input) = child.as_any_mut().downcast_mut::<InlineInput>() {
                input.field.id = input_id;
            }
        }
        self
    }

    /// Disabled field: chips and text become inactive. Accepts a fixed value
    /// or a reactive signal.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_disabled(mut self, disabled: impl Into<Prop<bool>>) -> Self {
        let (disabled, bind) = disabled.into().into_parts();
        self.disabled = disabled;
        let flags = self.retained.flags().clone();
        self.disabled_bind = bind.map(|b| b.marking(flags, Dirty::PAINT | Dirty::TEXT));
        self.push_disabled();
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

    /// Carries the disabled state to the typing field (which blocks its
    /// own input).
    fn push_disabled(&mut self) {
        let disabled = self.disabled;
        if let Some(input) = self.input_mut() {
            input.set_disabled(disabled);
        }
    }

    /// Applies the disabled signal; true when it changed.
    fn sync_disabled(&mut self) -> bool {
        let changed = Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        if changed {
            self.push_disabled();
        }
        changed
    }

    /// Initial values (a constant, or a reactive source that replaces them).
    /// Empty, duplicate and excess values are dropped as the user's would be.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_values(mut self, values: impl Into<Prop<Vec<String>>>) -> Self {
        let (values, bind) = values.into().into_parts();
        let flags = self.retained.flags().clone();
        self.values_bind = bind.map(|b| b.marking(flags, Dirty::ALL));
        self.replace_values(values);
        self
    }

    /// Characters that create a chip (Enter always does). Default `[',']`.
    pub fn with_separators(mut self, separators: &[char]) -> Self {
        self.separators = separators.to_vec();
        self
    }

    /// Maximum number of chips; further values are refused.
    pub fn with_max_items(mut self, max: usize) -> Self {
        self.max_items = Some(max);
        let values = self.values.clone();
        self.replace_values(values);
        self
    }

    /// Accepts a value already present (default `false`).
    pub fn with_allow_duplicates(mut self, allow: bool) -> Self {
        self.allow_duplicates = allow;
        let values = self.values.clone();
        self.replace_values(values);
        self
    }

    /// Outlined (default) or Filled shape.
    pub fn with_variant(mut self, variant: TextFieldVariant) -> Self {
        self.variant = variant;
        if let Some(input) = self.input_mut() {
            input.set_variant(variant);
        }
        self.retained
            .mark(iron_engine_core::core::dirty::Dirty::LAYOUT);
        self
    }

    /// Explicit changes over the theme's slot of the field shape
    /// (`TextField` or `TextFieldFilled`), its interaction states included.
    /// The inline text field paints the shape and keeps the style.
    pub fn style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        self.input_ref().map_or(
            &iron_controls::widget_kit::style::StyleOverride::NONE,
            Md3TextField::style,
        )
    }

    /// Per-instance style of the field shape: what it sets replaces the
    /// theme's value for this field only.
    #[must_use]
    pub fn with_style(mut self, style: iron_controls::widget_kit::style::StyleOverride) -> Self {
        self.set_style(style);
        self
    }

    /// Changes the per-instance style of the field shape and repaints, only
    /// if it changed.
    pub fn set_style(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
        if *self.style() != style {
            if let Some(input) = self.input_mut() {
                input.set_style(style);
            }
            self.retained
                .mark(iron_engine_core::core::dirty::Dirty::PAINT);
        }
    }

    /// Called with the whole list after each change made by the user.
    pub fn with_on_change(mut self, callback: impl Fn(&[String]) + 'static) -> Self {
        self.on_change.set(Rc::new(callback));
        self
    }

    /// The chips' values, in order.
    pub fn values(&self) -> &[String] {
        &self.values
    }

    /// Text being typed (not yet a chip).
    pub fn input_text(&self) -> &str {
        self.input_ref().map_or("", |input| input.value())
    }

    /// Index of the focused chip, if a chip has the keyboard.
    pub fn focused_chip(&self) -> Option<usize> {
        match self.focus? {
            Slot::Input => None,
            Slot::Chip(id) => self.chip_index(id),
        }
    }

    fn input_ref(&self) -> Option<&Md3TextField> {
        self.children
            .last()?
            .downcast_ref::<InlineInput>()
            .map(|slot| &slot.field)
    }

    /// Mutable access marks the slot: the caller may change anything.
    fn input_mut(&mut self) -> Option<&mut Md3TextField> {
        let slot = self.children.last_mut()?.downcast_mut::<InlineInput>()?;
        slot.retained.mark(Dirty::ALL);
        Some(&mut slot.field)
    }

    fn chip_index(&self, id: WidgetId) -> Option<usize> {
        self.children
            .iter()
            .take(self.values.len())
            .position(|child| child.id() == id)
    }

    fn slot_at(&self, index: usize) -> Slot {
        if index < self.values.len() {
            if let Some(child) = self.children.get(index) {
                return Slot::Chip(child.id());
            }
        }
        Slot::Input
    }

    fn rect_of(&self, index: usize) -> LayoutRect {
        self.child_rects.get(index).copied().unwrap_or_default()
    }

    fn forward_input(&mut self, event: &DomEvent) -> EventResponse {
        let rect = self.rect_of(self.values.len());
        match self.children.last_mut() {
            Some(input) => input.handle_event(event, rect),
            None => EventResponse::Ignored,
        }
    }

    fn send_focus(&mut self, slot: Slot, focused: bool) {
        let kind = if focused {
            DomEventKind::Focus
        } else {
            DomEventKind::Blur
        };
        let index = match slot {
            Slot::Input => self.values.len(),
            Slot::Chip(id) => match self.chip_index(id) {
                Some(index) => index,
                None => return,
            },
        };
        let rect = self.rect_of(index);
        if let Some(child) = self.children.get_mut(index) {
            child.handle_event(&DomEvent::new(kind), rect);
        }
    }

    fn move_focus(&mut self, to: Slot) {
        let from = self.focus;
        if from == Some(to) {
            return;
        }
        if let Some(prev) = from {
            self.send_focus(prev, false);
        }
        self.send_focus(to, true);
        self.focus = Some(to);
    }

    fn set_input_text(&mut self, text: &str) {
        if let Some(input) = self.input_mut() {
            input.set_value(text.to_owned());
            input.set_cursor_pos(iron_engine_core::text::grapheme_count(text));
            input.set_selection_anchor(None);
        }
    }

    fn notify(&mut self) {
        // The bound signal first, then the callback (the order of every
        // `with_on_change`).
        if let Some(bind) = &self.values_bind {
            bind.write(self.values.clone());
        }
        self.on_change.call(self.values.as_slice());
    }

    /// Creates a chip from `text` (trimmed) when it is allowed.
    fn add_value(&mut self, text: &str) -> bool {
        let text = text.trim();
        if text.is_empty() {
            return false;
        }
        if !self.allow_duplicates && self.values.iter().any(|v| v == text) {
            return false;
        }
        if self.max_items.is_some_and(|max| self.values.len() >= max) {
            return false;
        }
        let index = self.values.len();
        self.values.push(text.to_owned());
        self.children
            .insert(index, Box::new(ChipItem::new(text, self.pending.clone())));
        self.retained
            .mark(iron_engine_core::core::dirty::Dirty::LAYOUT);
        self.notify();
        true
    }

    /// Enter: the typed text becomes a chip; a refused text stays typed. With
    /// validators the entry is judged first: one they reject stays typed
    /// with their message, and an asynchronous answer is waited for (the
    /// chip is made in `tick` when it accepts).
    fn commit_input(&mut self) {
        let text = self.input_text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        if self.validation.is_set() {
            self.validate(iron_controls::widget_kit::field_validation::ValidationTrigger::Submit);
            if self.status.is_rejected() {
                return;
            }
            if self.validation.is_validating() {
                self.validation.hold_submit();
                return;
            }
        }
        if self.add_value(&text) {
            self.set_input_text("");
        }
    }

    /// Splits the typed text plus `extra` at the separators (and line
    /// breaks) and creates every chip allowed. The last piece stays typed
    /// when refused, so a rejected duplicate is not lost.
    fn add_split(&mut self, extra: &str) {
        let full = format!("{}{}", self.input_text(), extra);
        let separators = self.separators.clone();
        let parts: Vec<String> = full
            .split(|c: char| separators.contains(&c) || matches!(c, '\n' | '\r'))
            .map(str::to_owned)
            .collect();
        let last = parts.len().saturating_sub(1);
        let mut tail = String::new();
        let mut rejected = false;
        for (index, part) in parts.iter().enumerate() {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            // A piece the synchronous validators reject is refused as a
            // duplicate is; the last one stays typed with their message.
            let judged = self.validation.first_error(trimmed).is_none();
            if !(judged && self.add_value(trimmed)) && index == last {
                tail = trimmed.to_owned();
                rejected |= !judged;
            }
        }
        self.set_input_text(&tail);
        if rejected {
            self.validate(iron_controls::widget_kit::field_validation::ValidationTrigger::Submit);
        }
    }

    fn remove_at(&mut self, index: usize) -> bool {
        if index >= self.values.len() {
            return false;
        }
        self.values.remove(index);
        self.children.remove(index);
        self.retained
            .mark(iron_engine_core::core::dirty::Dirty::LAYOUT);
        self.notify();
        true
    }

    /// Focus after the chip at `index` left: the chip that took its place,
    /// else the previous chip, else the text.
    fn focus_after_removal(&mut self, index: usize) {
        let next = if index < self.values.len() {
            self.slot_at(index)
        } else if index > 0 && index - 1 < self.values.len() {
            self.slot_at(index - 1)
        } else {
            Slot::Input
        };
        self.focus = None;
        self.move_focus(next);
    }

    /// Applies removal requests raised by chips since the last sync.
    fn sync_removals(&mut self) {
        let ids: Vec<WidgetId> = self.pending.borrow_mut().drain(..).collect();
        for id in ids {
            let Some(index) = self.chip_index(id) else {
                continue;
            };
            let was_focused = self.focus == Some(Slot::Chip(id));
            self.remove_at(index);
            if was_focused {
                self.focus_after_removal(index);
            }
        }
    }

    /// Replaces the values from code: normalised, no `on_change`. Chips are
    /// rebuilt; the text keeps its state. Returns `true` when they changed.
    fn replace_values(&mut self, values: Vec<String>) -> bool {
        let mut next: Vec<String> = Vec::new();
        for value in values {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !self.allow_duplicates && next.iter().any(|v| v == trimmed) {
                continue;
            }
            if self.max_items.is_some_and(|max| next.len() >= max) {
                break;
            }
            next.push(trimmed.to_owned());
        }
        if next == self.values {
            return false;
        }
        let input = self.children.pop();
        self.children.clear();
        self.pending.borrow_mut().clear();
        for value in &next {
            self.children
                .push(Box::new(ChipItem::new(value, self.pending.clone())));
        }
        if let Some(input) = input {
            self.children.push(input);
        }
        if self.focus.is_some_and(|slot| match slot {
            Slot::Chip(id) => !self.children.iter().any(|c| c.id() == id),
            Slot::Input => false,
        }) {
            self.focus = Some(Slot::Input);
        }
        self.values = next;
        self.retained
            .mark(iron_engine_core::core::dirty::Dirty::LAYOUT);
        true
    }

    fn sync_values(&mut self) -> bool {
        match self.values_bind.as_ref().and_then(Bind::take) {
            Some(values) => self.replace_values(values),
            None => false,
        }
    }

    fn key(&mut self, code: u32, ctrl: bool, event: &DomEvent) -> EventResponse {
        // In RTL the earlier chips are to the right, so the arrow that
        // points at them is ArrowRight.
        let code = match (self.rtl, code) {
            (true, LEFT) => RIGHT,
            (true, RIGHT) => LEFT,
            (_, code) => code,
        };
        match self.focus {
            None => EventResponse::Ignored,
            Some(Slot::Input) => {
                if ctrl && code == KEY_V {
                    return self.paste_or_forward(event);
                }
                let text_empty = self.input_text().is_empty();
                let caret_at_start = self.input_ref().is_some_and(|input| {
                    input.cursor_pos() == 0 && input.selected_range().is_empty()
                });
                match code {
                    ENTER => {
                        if self.input_text().trim().is_empty() {
                            EventResponse::Ignored
                        } else {
                            self.commit_input();
                            EventResponse::Consumed
                        }
                    }
                    BACKSPACE if text_empty && !self.values.is_empty() => {
                        self.move_focus(self.slot_at(self.values.len() - 1));
                        EventResponse::Consumed
                    }
                    LEFT if caret_at_start && !self.values.is_empty() => {
                        self.move_focus(self.slot_at(self.values.len() - 1));
                        EventResponse::Consumed
                    }
                    _ => self.forward_input(event),
                }
            }
            Some(Slot::Chip(id)) => {
                let Some(index) = self.chip_index(id) else {
                    self.focus = None;
                    return EventResponse::Ignored;
                };
                match code {
                    LEFT => {
                        if index > 0 {
                            self.move_focus(self.slot_at(index - 1));
                        }
                        EventResponse::Consumed
                    }
                    RIGHT => {
                        if index + 1 < self.values.len() {
                            self.move_focus(self.slot_at(index + 1));
                        } else {
                            self.move_focus(Slot::Input);
                            let end = iron_engine_core::text::grapheme_count(self.input_text());
                            if let Some(input) = self.input_mut() {
                                input.set_cursor_pos(end);
                            }
                        }
                        EventResponse::Consumed
                    }
                    BACKSPACE | DELETE => {
                        self.remove_at(index);
                        self.focus_after_removal(index);
                        EventResponse::Consumed
                    }
                    _ => EventResponse::Ignored,
                }
            }
        }
    }

    /// Ctrl+V: a clipboard with separators becomes chips; anything else goes
    /// to the text field's own paste.
    fn paste_or_forward(&mut self, event: &DomEvent) -> EventResponse {
        let clip = crate::services::widget_clipboard()
            .get_text()
            .unwrap_or_default();
        let separators = self.separators.clone();
        if clip
            .chars()
            .any(|c| separators.contains(&c) || matches!(c, '\n' | '\r'))
        {
            self.add_split(&clip);
            EventResponse::Consumed
        } else {
            self.forward_input(event)
        }
    }

    fn text_input(&mut self, text: &str, event: &DomEvent) -> EventResponse {
        if self.focus != Some(Slot::Input) {
            return EventResponse::Ignored;
        }
        if text.chars().any(|c| self.separators.contains(&c)) {
            self.add_split(text);
            return EventResponse::Consumed;
        }
        self.forward_input(event)
    }
}

impl Widget for Md3ChipsField {
    fn id(&self) -> WidgetId {
        self.id
    }

    iron_controls::autofocus!(widget field autofocus, target |this| this.input_id());

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.clean(&self.children)
    }

    /// The binds mark the field when their source changes, so a
    /// bound field rests too; before, any bind kept it ticking every frame.
    fn tick_idle(&self) -> bool {
        !self.values_bind.as_ref().is_some_and(Bind::has_pending)
            && !self.disabled_bind.as_ref().is_some_and(Bind::has_pending)
            && self.validation.is_idle()
            && self.retained.idle(&self.children)
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The values bind is applied by `tick` (it marks the field),
        // not read here (a retired pattern).
        self.autofocus.on_layout(self.input_id(), !self.disabled);
        self.strings = ctx.strings();
        self.metrics = ctx.ui_metrics;
        self.validation.set_context(self.strings, &ctx.motion);
        self.status.sync();
        self.push_status();
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.retained
                .mark(iron_engine_core::core::dirty::Dirty::TEXT);
        }
        // One layout node per child, in order (geometry matches
        // children to nodes by position). The label slot is the top padding
        // of the wrapping row instead of a node of its own.
        let label_h = self
            .metrics
            .text_height(self.metrics.components().chips_field.label_slot);
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_align_items(iron_engine_core::layout::AlignItems::Center)
            .with_gap(self.metrics.components().chips_field.chip_gap)
            .with_padding(
                label_h + self.metrics.components().chips_field.chip_gap,
                16.0,
                self.metrics.components().chips_field.chip_gap
                    + self.support_height(self.support_wrap_width()),
                16.0,
            );
        self.max_width.apply(&mut style);
        style.flex_shrink = 0.0;
        style.wrap = iron_engine_core::layout::FlexWrap::Wrap;
        style.align_content = Some(iron_engine_core::layout::AlignContent::Center);
        style.min_height = CssValue::Dp(label_h + field_body_height(self.metrics, true));
        let filled = self.variant == TextFieldVariant::Filled;
        let key = iron_engine_core::layout::layout_key(&(
            iron_engine_core::core::dirty::RetainedContainer::children_key(&self.children),
            self.values.len(),
            filled,
            self.status.layout_key(),
        ));
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let mut nodes = Vec::with_capacity(self.children.len());
        for child in &mut self.children {
            nodes.push(child.laid_out(engine, ctx));
        }
        let root = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(root, &nodes);
        self.retained.record(engine, start, root, ctx, &style, key)
    }

    fn update_layout_boxes(&mut self, box_map: &LayoutBoxes) {
        self.child_rects = self
            .children
            .iter()
            .map(|child| box_map.get(&child.id()).copied().unwrap_or_default())
            .collect();
        for child in &mut self.children {
            child.update_layout_boxes(box_map);
        }
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        // The inline input paints the one shape of the whole field.
        let body = LayoutRect::new(
            rect.x,
            rect.y
                + self
                    .metrics
                    .text_height(self.metrics.components().chips_field.label_slot),
            rect.width,
            (rect.height
                - self
                    .metrics
                    .text_height(self.metrics.components().chips_field.label_slot)
                - self.support_height(self.support_wrap_width()))
            .max(0.0),
        );
        if let Some(input) = self.input_ref() {
            input.paint_shape(body, None, clip, theme, instances);
        }
        // The spinner of an asynchronous validator that waits.
        if self.validation.is_validating() {
            self.validation
                .paint(self.spinner_slot(), theme.scheme().primary, clip, instances);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let color = if self.status.is_invalid() && !self.disabled {
            s.error
        } else if self.focus.is_some() {
            s.primary
        } else {
            s.on_surface_variant
        };
        if !self.status.is_empty() {
            let row = self.support_height(self.support_wrap_width());
            self.status.paint_row(
                self.metrics,
                rect,
                rect.y + rect.height - row,
                clip,
                theme,
                self.disabled,
                self.rtl,
                text_commands,
            );
        }
        // The label, with the required marker after it on a required field.
        let label = self.status.label(&self.label);
        let style = self.metrics.type_style(TypeRole::BodySmall);
        let top = rect.y + self.metrics.text_height(4.0);
        let baseline = top + style.line_height * 0.5 + baseline_offset(style.size) - 0.55;
        // The label sits at the start edge (the right one in RTL).
        let x = if self.rtl {
            rect.x + rect.width - 16.0 - styled_text_width(&label, &style)
        } else {
            rect.x + 16.0
        };
        text_commands.push(TextDrawCommand::styled(
            label.into_owned(),
            x,
            baseline,
            &style,
            color.to_linear_f32_rgba(),
            clip.intersect(LayoutRect::new(
                rect.x,
                rect.y,
                rect.width,
                self.metrics
                    .text_height(self.metrics.components().chips_field.label_slot),
            ))
            .to_array(),
        ));
    }

    fn set_wakeup_notifier(&mut self, wake: HostWake) {
        Bind::wake(self.values_bind.as_ref(), &wake);
        Bind::wake(self.disabled_bind.as_ref(), &wake);
        self.status.set_wake(&wake);
        self.validation.set_wake(&wake);
        for child in &mut self.children {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut active = self.sync_values();
        active |= self.sync_disabled();
        if self.status.sync() {
            self.retained
                .mark(iron_controls::widget_kit::field_status::STATUS_DIRTY);
            active = true;
        }
        // The asynchronous validator: its delay, its answer, and the chip an
        // Enter held for the answer.
        let polled = self.validation.poll(&mut self.status);
        if polled.changed {
            self.retained.mark(
                iron_controls::widget_kit::field_status::STATUS_DIRTY
                    .union(iron_controls::widget_kit::field_validation::VALIDATION_DIRTY),
            );
        }
        if polled.submit && !self.status.is_rejected() {
            let text = self.input_text().trim().to_owned();
            if !text.is_empty() && self.add_value(&text) {
                self.set_input_text("");
            }
        }
        if self.validation.tick_spinner(dt) {
            self.retained.mark(Dirty::PAINT);
            active = true;
        }
        active |= polled.changed || polled.waiting;
        self.push_status();
        for child in &mut self.children {
            active |= tick_child(child.as_mut(), dt);
        }
        active
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    /// Keyboard events reach the field before the focused chip or the text,
    /// so the field can move the focus between its parts. Other events go
    /// to the child they target.
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        if self.disabled && !matches!(event.kind, DomEventKind::Blur) {
            return EventResponse::Ignored;
        }
        if target == self.id {
            return self.handle_event(event, rect);
        }
        let Some(index) = self.children.iter().position(|c| c.id() == target) else {
            return EventResponse::Ignored;
        };
        let slot = self.slot_at(index);
        match event.kind {
            DomEventKind::Focus => self.focus = Some(slot),
            DomEventKind::Blur => {
                if self.focus == Some(slot) {
                    self.focus = None;
                }
            }
            DomEventKind::KeyDown { .. } | DomEventKind::TextInput(_) if self.focus.is_some() => {
                let response = self.handle_event(event, rect);
                self.sync_removals();
                return response;
            }
            _ => {}
        }
        let Some(child) = self.children.get_mut(index) else {
            return EventResponse::Ignored;
        };
        let response = child.dispatch_event_to_target(target, event, rect);
        self.sync_removals();
        response
    }

    fn handle_event(&mut self, event: &DomEvent, _rect: LayoutRect) -> EventResponse {
        if self.disabled && !matches!(event.kind, DomEventKind::Blur) {
            return EventResponse::Ignored;
        }
        match &event.kind {
            DomEventKind::Focus => {
                if self.focus.is_none() {
                    self.move_focus(Slot::Input);
                }
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                if let Some(slot) = self.focus.take() {
                    self.send_focus(slot, false);
                    // Leaving a required field checks that it has a value,
                    // and the validators judge the typed entry.
                    if !self.disabled {
                        self.validate(
                            iron_controls::widget_kit::field_validation::ValidationTrigger::Blur,
                        );
                    }
                }
                EventResponse::Handled
            }
            DomEventKind::KeyDown { key_code, ctrl, .. } => {
                let (code, ctrl) = (*key_code, *ctrl);
                let (text_before, count_before) = (self.input_text().to_owned(), self.values.len());
                let response = self.key(code, ctrl, event);
                self.recheck(&text_before, count_before);
                response
            }
            DomEventKind::TextInput(text) => {
                let text = text.clone();
                let (text_before, count_before) = (self.input_text().to_owned(), self.values.len());
                let response = self.text_input(&text, event);
                self.recheck(&text_before, count_before);
                response
            }
            DomEventKind::AccessibilityItem {
                target,
                activate: true,
            } => match self.chip_index(*target) {
                Some(index) => {
                    let was_focused = self.focus == Some(Slot::Chip(*target));
                    self.remove_at(index);
                    if was_focused {
                        self.focus_after_removal(index);
                    }
                    EventResponse::Consumed
                }
                None => EventResponse::Ignored,
            },
            _ => EventResponse::Ignored,
        }
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        // Busy while an asynchronous validator waits.
        Some(
            self.validation.annotate(
                self.status.annotate(
                    AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                        .with_label(self.label.clone())
                        .with_disabled(self.disabled),
                ),
            ),
        )
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let count = self.values.len();
        self.values
            .iter()
            .enumerate()
            .filter_map(|(index, value)| {
                let id = self.children.get(index)?.id();
                let node_rect = if self.child_rects.len() > index {
                    self.rect_of(index)
                } else {
                    rect
                };
                Some(
                    AccessibleNode::new(id, AccessibilityRole::ListItem, node_rect)
                        .with_label(fill(
                            self.strings.chip_removable_template,
                            &[value.as_str()],
                        ))
                        .with_focusable(true)
                        .with_focused(self.focus == Some(Slot::Chip(id)))
                        .with_position(index + 1, count),
                )
            })
            .collect()
    }
}

impl Md3ChipsField {
    with_max_width_builder!(
        /// The widest the field gets, in dp. The default is 480; `None`
        /// lets it take all the room its container gives.
        field max_width
    );
}
