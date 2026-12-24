//! # Material 3 Expressive range slider
//!
//! Two focusable thumbs (each one a `Slider` node in the semantic tree, "Minimum"
//! and "Maximum" by default) over the same Expressive track as [`Md3Slider`]:
//! gaps at the thumbs, stop indicators and step marks. The thumbs never
//! cross: pushing one past the other stops at it (minus the optional minimum
//! distance). The pointer grabs the nearest thumb; the keyboard follows the
//! APG multi-thumb pattern per thumb (arrows, PageUp/PageDown, Home/End up to the
//! allowed limit). `on_change((min, max))` fires on each distinct value and
//! `on_release((min, max))` once per release or keyboard confirmation.
//!
//! The thumbs are focus targets of their own: the widget publishes one hit box per thumb
//! (half of the track on each side of the midpoint between them) with the id of the
//! thumb and receives their events through `dispatch_event_to_target`. This way Tab
//! visits both and a click focuses the thumb it is about to move.
//!
//! Like [`Md3Slider`] it takes its colors from the `Slider` (thumbs),
//! `SliderTrack` and `SliderTick` style slots and its sizes from the theme's
//! `ComponentMetrics::slider`, shows its ticks and value labels as
//! [`SliderTicks`] and [`SliderValueLabel`] say, and keeps the same error,
//! required and interaction-event API. The press of the interaction events
//! is the drag of either thumb: `with_on_press_change(true)` when it starts.
//!
//! [`Md3Slider`]: super::Md3Slider
//! [`SliderTicks`]: super::slider::SliderTicks
//! [`SliderValueLabel`]: super::slider::SliderValueLabel

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::Cell;
use std::rc::Rc;

use iron_controls::widget_kit::field_status::FieldStatus;
use iron_controls::widget_kit::held_lens::HeldLens;
use iron_controls::widget_kit::interaction_events::{InteractionEvents, InteractionSnapshot};
use iron_controls::widget_kit::state_fade::{ItemFade, StateMix};
use iron_controls::widget_kit::style::StyleOverride;
use iron_engine_core::layout::NodeId;
use md3_design::app_style::{InteractionState, StyleSlot};
use md3_design::SliderMetrics;

use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibleNode, AccessibleOrientation, AccessibleRange,
};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::{
    key_code, KEY_DOWN, KEY_END, KEY_HOME, KEY_LEFT, KEY_PAGE_DOWN, KEY_PAGE_UP, KEY_RIGHT, KEY_UP,
};
use super::slider::{
    paint_value_label, paint_value_label_text, slider_display_builders, value_label_box,
    vertical_style, Formatter, PartFades, SliderColors, SliderDisplay, SliderOrientation,
    TrackAxis, TrackPaint,
};

type RangeCallback = iron_controls::widget_kit::callback::Callback<dyn Fn((f32, f32))>;

/// Slider with two thumbs (minimum and maximum of a range).
pub struct Md3RangeSlider {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Widget identifier.
    pub id: WidgetId,
    thumb_ids: [WidgetId; 2],
    // The name and the disabled state are private and changed through
    // setters that mark.
    name: String,
    /// Accessible description, read after the name. Not painted.
    accessible_description: Option<String>,
    /// `None` uses the localized default handle names.
    thumb_labels: Option<[String; 2]>,
    strings: &'static UiStrings,
    disabled: bool,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)).
    autofocus: iron_controls::widget_kit::autofocus::Autofocus,
    values: [f32; 2],
    min: f32,
    max: f32,
    steps: u32,
    min_distance: f32,
    orientation: SliderOrientation,
    active: usize,
    dragging: bool,
    /// The lens the thumb in use turns into while it is dragged.
    lens: HeldLens,
    focused: bool,
    on_change: RangeCallback,
    on_release: RangeCallback,
    formatter: Option<Formatter>,
    number_format: Option<NumberFormat>,
    values_bind: Option<Bind<(f32, f32)>>,
    disabled_bind: Option<Bind<bool>>,
    /// Widget rectangle in the last frame (thumb events arrive with
    /// the thumb rectangle).
    last_rect: Cell<LayoutRect>,
    /// Thumb whose side of the track the pointer is on.
    hovered: Option<usize>,
    /// Per-instance state styles over the theme's `Slider` slot.
    style: StyleOverride,
    /// Style of each thumb's interaction state; the fade follows the thumb
    /// that is dragged, hovered or focused.
    thumbs_fade: ItemFade<usize>,
    /// The same for the inactive track and the tick marks, which follow the
    /// thumb in use (or the state of the whole control).
    parts: PartFades,
    /// Tick marks and value labels.
    display: SliderDisplay,
    retained: Retained,
    /// Text direction of the last layout (horizontal mirrored in RTL).
    rtl: bool,
    /// The pointer is over the control (either thumb's half of the track).
    pointer_over: bool,
    /// The pointer left one thumb's half; the next tick settles it, unless
    /// it entered the other half first.
    leave_pending: bool,
    /// The interaction events reported to the app (hover, focus, press,
    /// long press, double click) and the signals they are published to.
    interaction: InteractionEvents,
    /// The error and the required flag.
    status: FieldStatus,
}

impl std::fmt::Debug for Md3RangeSlider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3RangeSlider")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("values", &self.values)
            .field("min", &self.min)
            .field("max", &self.max)
            .field("steps", &self.steps)
            .field("orientation", &self.orientation)
            .field("active", &self.active)
            .field("dragging", &self.dragging)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Md3RangeSlider {
    /// Range over `min..=max` (inverted bounds are swapped; non-finite
    /// bounds become 0..=1). `values` is `(start, end)` (sorted on input)
    /// or a `Signal<(f32, f32)>` (a writable signal receives the changes).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(
        name: impl Into<String>,
        min: f32,
        max: f32,
        values: impl Into<Prop<(f32, f32)>>,
    ) -> Self {
        let (values, values_bind) = values.into().into_parts();
        let (mut min, mut max) = if min.is_finite() && max.is_finite() {
            (min, max)
        } else {
            (0.0, 1.0)
        };
        if min > max {
            std::mem::swap(&mut min, &mut max);
        }
        let mut slider = Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            thumb_ids: [WidgetId::next(), WidgetId::next()],
            name: name.into(),
            accessible_description: None,
            thumb_labels: None,
            strings: UiStrings::of(Locale::default()),
            disabled: false,
            autofocus: iron_controls::widget_kit::autofocus::Autofocus::NONE,
            values: [min, max],
            min,
            max,
            steps: 0,
            min_distance: 0.0,
            orientation: SliderOrientation::Horizontal,
            active: 0,
            dragging: false,
            lens: HeldLens::default(),
            focused: false,
            on_change: RangeCallback::none(),
            on_release: RangeCallback::none(),
            formatter: None,
            number_format: None,
            values_bind: None,
            disabled_bind: None,
            last_rect: Cell::new(LayoutRect::new(0.0, 0.0, 0.0, 0.0)),
            hovered: None,
            style: StyleOverride::NONE,
            thumbs_fade: ItemFade::default(),
            parts: PartFades::default(),
            display: SliderDisplay::default(),
            retained: Retained::new(),
            rtl: false,
            pointer_over: false,
            leave_pending: false,
            interaction: InteractionEvents::NONE,
            status: FieldStatus::new(),
        };
        slider.values = slider.normalize(values);
        slider.values_bind = values_bind.map(|b| b.marking(slider.retained.handle(), Dirty::PAINT));
        slider
    }

    with_id_builder!();
    iron_controls::style_override_builders!();
    slider_display_builders!();
    // As on the slider: no line under it and no error colors of its own;
    // the status reaches the `error` style state and assistive technology.
    iron_controls::field_status_builders!(field status, retained retained, no_supporting);
    iron_controls::autofocus!(builders field autofocus);
    iron_controls::interaction_event_builders!(field interaction);

    /// The interaction state the style of thumb `thumb` follows: hovered
    /// with the pointer on its side of the track, `dragged` and pressed
    /// while it is dragged, focused when it holds the visible focus; with
    /// the error of the control.
    fn thumb_state(&self, thumb: usize) -> InteractionState {
        if self.disabled {
            return self.status.state(InteractionState::REST.disabled(true));
        }
        let dragged = self.dragging && self.active == thumb;
        self.status.state(
            InteractionState::REST
                .hovered(self.hovered == Some(thumb))
                .pressed(dragged)
                .dragged(dragged)
                .focused(
                    self.focused
                        && self.active == thumb
                        && iron_engine_core::core::interaction::focus_visible(),
                ),
        )
    }

    /// The interaction state the inactive track and the ticks follow: that
    /// of the thumb in use, else the control's own (disabled, error).
    fn track_state(&self) -> InteractionState {
        match self.hot_thumb() {
            Some(thumb) => self.thumb_state(thumb),
            None => self
                .status
                .state(InteractionState::REST.disabled(self.disabled)),
        }
    }

    /// Hovered, pressed (a thumb is dragged) and focused (a thumb has the
    /// focus), for the interaction events.
    fn snapshot(&self) -> InteractionSnapshot {
        InteractionSnapshot::new(self.pointer_over, self.dragging, self.focused)
    }

    /// Follows the pointer over the whole control for the interaction
    /// events. Crossing from one thumb's half to the other leaves one hit box
    /// and enters the other: the leave waits for the next tick, so that is
    /// not reported as the pointer leaving the control.
    fn track_pointer(&mut self, event: &DomEvent, rect: LayoutRect) {
        match event.kind {
            DomEventKind::PointerEnter => {
                self.pointer_over = true;
                self.leave_pending = false;
            }
            DomEventKind::PointerMove { .. } => {
                self.pointer_over = rect.contains_point(event.client_x, event.client_y);
                self.leave_pending &= self.pointer_over;
            }
            DomEventKind::PointerLeave if self.pointer_over => {
                self.leave_pending = true;
                self.retained.mark(Dirty::TICK);
            }
            DomEventKind::PointerCancel => {
                self.pointer_over = false;
                self.leave_pending = false;
            }
            _ => {}
        }
    }

    /// Track and handle sizes, from the theme of the last layout.
    pub fn geometry(&self) -> SliderMetrics {
        self.metrics.components().slider
    }

    /// Accessible name of the control.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// A new accessible name (not painted; read by assistive technology).
    pub fn set_name(&mut self, name: impl Into<String>) {
        let name = name.into();
        if self.name != name {
            self.name = name;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Accessible description, read after the name (for example the
    /// supporting text of a settings row). Not painted.
    pub fn with_accessible_description(mut self, description: impl Into<String>) -> Self {
        let description = description.into();
        self.accessible_description = (!description.is_empty()).then_some(description);
        self
    }

    /// Whether the control is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Disables or enables the control (repaints it). A bound disabled
    /// source keeps writing its own value.
    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Whether the value label of thumb `thumb` shows now (see
    /// [`Self::with_value_label`]): every thumb with
    /// [`SliderValueLabel::Always`](super::slider::SliderValueLabel::Always),
    /// else the thumb in use while it is dragged or, with `OnFocus`, focused.
    pub fn shows_value_label(&self, thumb: usize) -> bool {
        let label = self.display.value_label;
        if label == super::slider::SliderValueLabel::Always {
            return true;
        }
        thumb == self.active && label.shows(self.dragging, self.focused && !self.disabled)
    }

    /// The thumb that is dragged, hovered or shows the focus.
    fn hot_thumb(&self) -> Option<usize> {
        if self.disabled {
            return None;
        }
        let focus = self.focused && iron_engine_core::core::interaction::focus_visible();
        if self.dragging || (self.hovered.is_none() && focus) {
            Some(self.active)
        } else {
            self.hovered
        }
    }

    /// Follows the thumb under the pointer for the style by state. The event
    /// answers stay as they are; the paint is marked only when a state style
    /// could show the change.
    fn track_hover(&mut self, event: &DomEvent, rect: LayoutRect) {
        if !self.thumbs_fade.is_styled() && !self.parts.is_styled() {
            // Nothing reads the hovered thumb.
            self.hovered = None;
            return;
        }
        let hovered = match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => (!self.disabled
                && rect.contains_point(event.client_x, event.client_y))
            .then(|| self.nearest(rect, event.client_x, event.client_y)),
            DomEventKind::PointerLeave | DomEventKind::PointerCancel | DomEventKind::Blur => None,
            _ => return,
        };
        if hovered != self.hovered {
            self.hovered = hovered;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Discrete steps, as in [`super::Md3Slider::with_steps`].
    pub fn with_steps(mut self, steps: u32) -> Self {
        self.steps = steps;
        self.values = self.normalize((self.values[0], self.values[1]));
        self
    }

    /// Minimum distance between the thumbs (clamped to the span).
    pub fn with_min_distance(mut self, distance: f32) -> Self {
        self.min_distance = if distance.is_finite() {
            distance.max(0.0).min(self.max - self.min)
        } else {
            0.0
        };
        self.values = self.normalize((self.values[0], self.values[1]));
        self
    }

    /// Sets the orientation of the control (horizontal or vertical).
    pub fn with_orientation(mut self, orientation: SliderOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    with_disabled_prop_builder!(
        /// Disables (or enables) the control, with a fixed or reactive value.
        bind_mark Dirty::PAINT, mark Dirty::PAINT
    );

    /// Accessible names of the thumbs (default "Minimum" and "Maximum", in the current language).
    pub fn with_thumb_labels(mut self, start: impl Into<String>, end: impl Into<String>) -> Self {
        self.thumb_labels = Some([start.into(), end.into()]);
        self
    }

    /// Sets the callback invoked on every change of the values.
    pub fn with_on_change(mut self, callback: impl Fn((f32, f32)) + 'static) -> Self {
        self.on_change.set(Rc::new(callback));
        self
    }

    /// Once per drag release and on every keyboard change.
    pub fn with_on_release(mut self, callback: impl Fn((f32, f32)) + 'static) -> Self {
        self.on_release.set(Rc::new(callback));
        self
    }

    /// Sets the text formatting of each value.
    pub fn with_value_formatter(mut self, format: impl Fn(f32) -> String + 'static) -> Self {
        self.formatter = Some(Rc::new(format));
        self
    }

    /// Accessible labels and values through the [`NumberFormat`] (F6).
    pub fn with_number_format(mut self, format: NumberFormat) -> Self {
        self.number_format = Some(format);
        self
    }

    /// Number format used in the accessible labels and values.
    pub fn number_format(&self) -> NumberFormat {
        self.number_format.clone().unwrap_or_else(|| {
            let digits = if self.max - self.min >= 10.0 || self.steps > 0 {
                0
            } else {
                2
            };
            NumberFormat::new().with_fraction_digits(digits, digits)
        })
    }

    /// Current values `(start, end)`.
    pub fn values(&self) -> (f32, f32) {
        (self.values[0], self.values[1])
    }

    /// Bounds `(minimum, maximum)` of the range.
    pub fn range(&self) -> (f32, f32) {
        (self.min, self.max)
    }

    /// Number of discrete steps between the bounds (0 = continuous).
    pub fn steps(&self) -> u32 {
        self.steps
    }

    /// Minimum distance between the thumbs, in range units.
    pub fn min_distance(&self) -> f32 {
        self.min_distance
    }

    /// Current orientation of the control.
    pub fn orientation(&self) -> SliderOrientation {
        self.orientation
    }

    /// Thumb ids (focus targets, hit boxes and semantic nodes).
    pub fn thumb_ids(&self) -> [WidgetId; 2] {
        self.thumb_ids
    }

    /// Thumb that receives the keyboard (0 = start, 1 = end).
    pub fn active_thumb(&self) -> usize {
        self.active
    }

    /// Whether a thumb is being dragged.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Programmatic change (sorted, clamped and stepped); silent.
    pub fn set_values(&mut self, values: (f32, f32)) {
        self.values = self.normalize(values);
        if let Some(bind) = &self.values_bind {
            bind.write(self.values());
        }
        self.retained.mark(Dirty::PAINT);
    }

    /// Value text of thumb `thumb` (0 = start, 1 = end).
    pub fn formatted_value(&self, thumb: usize) -> String {
        let v = self.thumb_value(thumb);
        match &self.formatter {
            Some(format) => format(v),
            None => self.number_format().format(f64::from(v)),
        }
    }

    /// Value of thumb `thumb` (0 = start, any other index = end).
    fn thumb_value(&self, thumb: usize) -> f32 {
        if thumb == 0 {
            self.values[0]
        } else {
            self.values[1]
        }
    }

    fn step_size(&self) -> Option<f32> {
        (self.steps > 0).then(|| (self.max - self.min) / (self.steps as f32 + 1.0))
    }

    fn snap(&self, value: f32) -> f32 {
        let value = value.max(self.min).min(self.max);
        match self.step_size() {
            Some(step) if step > 0.0 => (self.min + ((value - self.min) / step).round() * step)
                .max(self.min)
                .min(self.max),
            _ => value,
        }
    }

    fn normalize(&self, (a, b): (f32, f32)) -> [f32; 2] {
        let a = if a.is_finite() { a } else { self.values[0] };
        let b = if b.is_finite() { b } else { self.values[1] };
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let mut lo = self.snap(lo);
        let mut hi = self.snap(hi);
        if hi - lo < self.min_distance {
            hi = (lo + self.min_distance).min(self.max);
            lo = (hi - self.min_distance).max(self.min);
        }
        [lo, hi]
    }

    /// Allowed span of thumb `thumb` (stops at the other one, minus the distance).
    pub fn thumb_bounds(&self, thumb: usize) -> (f32, f32) {
        if thumb == 0 {
            (self.min, (self.values[1] - self.min_distance).max(self.min))
        } else {
            ((self.values[0] + self.min_distance).min(self.max), self.max)
        }
    }

    fn fraction(&self, value: f32) -> f32 {
        if self.max > self.min {
            ((value - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    fn axis(&self, rect: LayoutRect) -> TrackAxis {
        // In RTL the horizontal axis starts at the right edge; the painting
        // and the hit box use the same axis, so they follow.
        TrackAxis::new(rect, self.orientation, self.geometry()).mirrored(self.rtl)
    }

    fn thumb_dist(&self, rect: LayoutRect, thumb: usize) -> f32 {
        self.axis(rect)
            .dist_of(self.fraction(self.thumb_value(thumb)))
    }

    /// Center (x, y) of thumb `thumb`.
    pub fn thumb_center(&self, rect: LayoutRect, thumb: usize) -> (f32, f32) {
        let axis = self.axis(rect);
        axis.point(self.thumb_dist(rect, thumb))
    }

    /// Thumb hit box: the part of the widget on its side of the midpoint.
    pub fn thumb_hit_rect(&self, rect: LayoutRect, thumb: usize) -> LayoutRect {
        let axis = self.axis(rect);
        let mid = (self.thumb_dist(rect, 0) + self.thumb_dist(rect, 1)) * 0.5;
        let cross = match self.orientation {
            SliderOrientation::Horizontal => rect.height,
            SliderOrientation::Vertical => rect.width,
        };
        if thumb == 0 {
            axis.bar(0.0, mid, cross)
        } else {
            axis.bar(mid, axis.length(), cross)
        }
    }

    /// Value label of the thumb in use (the one dragged or focused).
    pub fn value_label_rect(&self, rect: LayoutRect) -> LayoutRect {
        self.thumb_label_rect(rect, self.active)
    }

    /// Value label of thumb `thumb`.
    pub fn thumb_label_rect(&self, rect: LayoutRect, thumb: usize) -> LayoutRect {
        value_label_box(
            &self.axis(rect),
            &self.metrics,
            self.thumb_dist(rect, thumb),
            &self.formatted_value(thumb),
        )
    }

    /// Thumb nearest to the point (tie: the one on the point's side).
    fn nearest(&self, rect: LayoutRect, x: f32, y: f32) -> usize {
        let axis = self.axis(rect);
        let t = axis.t_at(x, y);
        let value = self.min + (self.max - self.min) * t;
        let d0 = (value - self.values[0]).abs();
        let d1 = (value - self.values[1]).abs();
        if (d0 - d1).abs() <= f32::EPSILON {
            usize::from(value > self.values[1])
        } else {
            usize::from(d1 < d0)
        }
    }

    fn value_at(&self, rect: LayoutRect, x: f32, y: f32) -> f32 {
        self.min + (self.max - self.min) * self.axis(rect).t_at(x, y)
    }

    /// Moves thumb `thumb` (with stepping and without crossing); true when it changed.
    fn move_thumb(&mut self, thumb: usize, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        let Some(current) = self.values.get(thumb).copied() else {
            return false;
        };
        let (lo, hi) = self.thumb_bounds(thumb);
        let next = self.snap(value).max(lo).min(hi);
        if (next - current).abs() <= f32::EPSILON {
            return false;
        }
        if let Some(slot) = self.values.get_mut(thumb) {
            *slot = next;
        }
        if let Some(bind) = &self.values_bind {
            bind.write(self.values());
        }
        self.on_change.call(self.values());
        true
    }

    fn release(&self) {
        self.on_release.call(self.values());
    }

    fn keyboard_delta(&self, page: bool) -> f32 {
        match self.step_size() {
            Some(step) if page => step * ((self.steps as f32 + 1.0) / 10.0).round().max(1.0),
            Some(step) => step,
            None if page => (self.max - self.min) / 10.0,
            None => (self.max - self.min) / 100.0,
        }
    }

    fn sync_props(&mut self) -> bool {
        let mut changed = Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        changed |= self.status.sync();
        if let Some(values) = self.values_bind.as_ref().and_then(Bind::take) {
            let next = self.normalize(values);
            if next != self.values {
                self.values = next;
                changed = true;
            }
        }
        if changed {
            self.retained.mark(Dirty::PAINT);
        }
        changed
    }

    fn handle_width(&self, thumb: usize) -> f32 {
        self.geometry()
            .handle_width_for(self.dragging && self.active == thumb)
    }
}

impl Widget for Md3RangeSlider {
    fn ignores_position(&self) -> bool {
        true
    }
    // Keyboard focus goes to the thumbs; the initial focus to the first.
    iron_controls::autofocus!(widget field autofocus, target |this| this.thumb_ids[0]);
    iron_controls::interactive_leaf!(retained, interaction);

    fn requires_ordered_paint(&self) -> bool {
        self.lens.is_up()
    }

    fn ordered_paint(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::PaintCommand>,
    ) {
        if overlay || !self.lens.is_up() {
            iron_engine_core::scene::paint::append_paint(out, primitives, text);
            return;
        }
        // The two thumbs are the last shapes, in order.
        self.lens.paint_handle(
            (primitives.len() + self.active).saturating_sub(2),
            usize::from(self.orientation == SliderOrientation::Vertical),
            clip,
            theme,
            (primitives, text),
            out,
        );
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.autofocus.on_layout(self.thumb_ids[0], !self.disabled);
        self.sync_props();
        self.metrics = ctx.ui_metrics;
        self.lens
            .sync(ctx.ui_metrics.anatomy().held_handle, &ctx.motion);
        self.strings = ctx.strings();
        self.rtl = ctx.is_rtl();
        let state = self.track_state();
        let restyled = self.thumbs_fade.sync(StyleSlot::Slider, &self.style, ctx)
            | self.parts.sync(ctx, || state);
        if restyled {
            self.retained.mark(Dirty::PAINT);
        }
        let thickness = self
            .geometry()
            .handle_height
            .max(self.metrics.components().touch_target);
        let style = match self.orientation {
            SliderOrientation::Vertical => vertical_style(thickness, &self.metrics),
            SliderOrientation::Horizontal => {
                let mut style = FlexDivStyle::row()
                    .with_width(CssValue::Percent(100.0))
                    .with_height(CssValue::Dp(thickness));
                style.min_width = CssValue::Dp(self.metrics.components().touch_target * 2.0);
                style.min_height = CssValue::Dp(thickness);
                style.flex_shrink = 0.0;
                style
            }
        };
        let key = iron_engine_core::layout::engine::layout_key(&self.orientation);
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let geometry = self.geometry();
        // What the theme or the instance sets for the state of each thumb:
        // the fill and border are the handle's; the content color of the
        // thumb in use (or of the first one) is the active track's. The
        // inactive track and the ticks follow their own slots.
        let mix = |thumb: usize| {
            self.thumbs_fade.mix(
                theme,
                StyleSlot::Slider,
                &self.style,
                geometry.handle_height,
                thumb,
                || self.thumb_state(thumb),
            )
        };
        let mixes: [StateMix; 2] = [mix(0), mix(1)];
        let lead = mixes
            .get(self.hot_thumb().unwrap_or(0))
            .unwrap_or(&StateMix::NONE);
        let (track, tick) = self.parts.mixes(theme, geometry, || self.track_state());
        let colors = SliderColors::styled(
            self.disabled,
            theme,
            &self.style,
            geometry,
            lead,
            (&track, &tick),
        );
        let d0 = self.thumb_dist(rect, 0);
        let d1 = self.thumb_dist(rect, 1);
        let handles = [(d0, self.handle_width(0)), (d1, self.handle_width(1))];
        TrackPaint {
            axis: self.axis(rect),
            clip,
            handles: &handles,
            active: (d0, d1),
            steps: self.steps,
            ticks: self.display.ticks,
            colors: &colors,
            inside: theme
                .tokens()
                .shape
                .radius(md3_design::tokens::CornerRole::Minimal, 0.0),
            theme,
            style: &self.style,
            mixes: &mixes,
        }
        .paint(out);
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        for thumb in 0..2 {
            if self.shows_value_label(thumb) {
                paint_value_label(self.thumb_label_rect(rect, thumb), clip, theme, out);
            }
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        for thumb in 0..2 {
            if self.shows_value_label(thumb) {
                paint_value_label_text(
                    &self.metrics,
                    self.formatted_value(thumb),
                    self.thumb_label_rect(rect, thumb),
                    clip,
                    theme,
                    out,
                );
            }
        }
    }

    /// The thumbs have hit boxes of their own; the widget itself does not.
    fn is_hit_testable(&self) -> bool {
        false
    }

    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hit_boxes: &mut Vec<WidgetHitBox>,
        box_map: &mut LayoutBoxes,
    ) {
        self.last_rect.set(rect);
        for (thumb, id) in self.thumb_ids.iter().enumerate() {
            let r = self.thumb_hit_rect(rect, thumb);
            hit_boxes.push(WidgetHitBox {
                geometry: None,
                id: *id,
                rect: r,
                clip,
                z_layer: 0,
                is_focusable: !self.disabled,
            });
            box_map.insert(*id, r);
        }
    }

    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        let thumb = self.thumb_ids.iter().position(|id| *id == target);
        if target != self.id && thumb.is_none() {
            return EventResponse::Ignored;
        }
        let rect = match thumb {
            Some(i) => {
                if matches!(
                    event.kind,
                    DomEventKind::Focus
                        | DomEventKind::KeyDown { .. }
                        | DomEventKind::AccessibilitySetValue(_)
                ) {
                    self.active = i;
                }
                self.last_rect.get()
            }
            None => rect,
        };
        let response = self.handle_event(event, rect);
        if response != EventResponse::Ignored {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.interaction.intercepts(event) {
            return EventResponse::Consumed;
        }
        self.last_rect.set(rect);
        self.track_hover(event, rect);
        self.track_pointer(event, rect);
        let response = self.route(event, rect);
        if response != EventResponse::Ignored {
            self.retained.mark(Dirty::PAINT);
        }
        self.interaction.observe(
            event,
            self.snapshot(),
            self.disabled,
            Some(self.retained.flags()),
        );
        response
    }

    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.thumb_ids
            .get(self.active)
            .copied()
            .filter(|_| self.dragging)
    }

    /// The thumbs take the focus: a focus trap around the slider holds
    /// them.
    fn visit_focus_parts(&self, visit: &mut dyn FnMut(WidgetId)) {
        for id in self.thumb_ids {
            visit(id);
        }
    }

    fn is_focusable(&self) -> bool {
        false
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.thumbs_fade.set_reduced_motion(reduced);
        self.lens.set_reduced_motion(reduced);
        self.parts.set_reduced_motion(reduced);
    }

    fn tick(&mut self, dt: f32) -> bool {
        let changed = self.sync_props();
        if std::mem::take(&mut self.leave_pending) {
            // The pointer left without entering the other thumb's half.
            self.pointer_over = false;
            self.interaction.sync(self.snapshot());
        }
        let hot = if self.thumbs_fade.is_styled() {
            self.hot_thumb()
                .map(|thumb| (thumb, self.thumb_state(thumb)))
        } else {
            None
        };
        let mut fading = self.thumbs_fade.tick(|| hot, dt);
        if self.parts.is_styled() {
            fading |= self.parts.tick(self.track_state(), dt);
        }
        if fading {
            self.retained.mark(Dirty::PAINT);
        }
        let hold = self.interaction.tick(self.disabled);
        let lifting = self.lens.tick(dt, self.dragging);
        if lifting {
            self.retained.mark(Dirty::PAINT);
        }
        changed || fading || lifting || hold.waiting
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.interaction.set_wake(&wake);
        Bind::wake(self.values_bind.as_ref(), &wake);
        Bind::wake(self.disabled_bind.as_ref(), &wake);
        self.status.set_wake(&wake);
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(
            self.status.annotate(
                AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                    .with_label(self.name.clone())
                    .with_description(self.accessible_description.clone())
                    .with_disabled(self.disabled),
            ),
        )
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let axis = self.axis(rect);
        let touch = self
            .geometry()
            .handle_height
            .max(self.metrics.components().touch_target);
        self.thumb_ids
            .iter()
            .enumerate()
            .map(|(thumb, id)| {
                let (lo, hi) = self.thumb_bounds(thumb);
                let mut range = AccessibleRange::new(
                    f64::from(self.thumb_value(thumb)),
                    f64::from(lo),
                    f64::from(hi),
                );
                if let Some(step) = self.step_size() {
                    range = range.with_step(f64::from(step));
                }
                let d = self.thumb_dist(rect, thumb);
                let node = AccessibleNode::new(
                    *id,
                    AccessibilityRole::Slider,
                    axis.bar(d - touch * 0.5, d + touch * 0.5, touch),
                )
                .with_orientation(match self.orientation {
                    SliderOrientation::Horizontal => AccessibleOrientation::Horizontal,
                    SliderOrientation::Vertical => AccessibleOrientation::Vertical,
                })
                .with_label(match &self.thumb_labels {
                    Some(labels) => labels.get(thumb).cloned().unwrap_or_default(),
                    None => (if thumb == 0 {
                        self.strings.min_label
                    } else {
                        self.strings.max_label
                    })
                    .to_owned(),
                })
                .with_value(self.formatted_value(thumb))
                .with_description(self.accessible_description.clone())
                .with_range(range)
                .with_focusable(!self.disabled)
                .with_focused(self.focused && self.active == thumb && !self.disabled)
                .with_disabled(self.disabled);
                // Each thumb is an input of the range: required and invalid
                // reach it as they reach the group.
                self.status.annotate(node)
            })
            .collect()
    }
}

impl Md3RangeSlider {
    fn route(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                self.dragging = false;
                return EventResponse::Handled;
            }
            DomEventKind::PointerCancel => {
                self.dragging = false;
                return EventResponse::Handled;
            }
            _ => {}
        }
        if self.disabled {
            return EventResponse::Ignored;
        }
        let inside = rect.contains_point(event.client_x, event.client_y);
        match &event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                EventResponse::Handled
            }
            DomEventKind::PointerDown { x, y, .. } if inside => {
                self.active = self.nearest(rect, *x, *y);
                self.dragging = true;
                self.move_thumb(self.active, self.value_at(rect, *x, *y));
                EventResponse::Consumed
            }
            DomEventKind::PointerMove { x, y } if self.dragging => {
                self.move_thumb(self.active, self.value_at(rect, *x, *y));
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } if self.dragging => {
                self.dragging = false;
                self.release();
                EventResponse::Consumed
            }
            DomEventKind::Click if inside => EventResponse::Consumed,
            DomEventKind::AccessibilityItem { target, .. } => {
                match self.thumb_ids.iter().position(|id| id == target) {
                    Some(i) => {
                        self.active = i;
                        EventResponse::Handled
                    }
                    None => EventResponse::Ignored,
                }
            }
            DomEventKind::AccessibilitySetValue(text) => match text.trim().parse::<f32>() {
                Ok(v) => {
                    if self.move_thumb(self.active, v) {
                        self.release();
                    }
                    EventResponse::Consumed
                }
                Err(_) => EventResponse::Ignored,
            },
            _ => {
                let thumb = self.active;
                let current = self.thumb_value(thumb);
                let (lo, hi) = self.thumb_bounds(thumb);
                // In RTL, Right decreases and Left increases (horizontal).
                let mirrored = self.rtl && self.orientation == SliderOrientation::Horizontal;
                let (right_key, left_key) = if mirrored {
                    (KEY_LEFT, KEY_RIGHT)
                } else {
                    (KEY_RIGHT, KEY_LEFT)
                };
                let target = match key_code(event) {
                    Some(k) if k == right_key || k == KEY_UP => {
                        current + self.keyboard_delta(false)
                    }
                    Some(k) if k == left_key || k == KEY_DOWN => {
                        current - self.keyboard_delta(false)
                    }
                    Some(KEY_PAGE_UP) => current + self.keyboard_delta(true),
                    Some(KEY_PAGE_DOWN) => current - self.keyboard_delta(true),
                    Some(KEY_HOME) => lo,
                    Some(KEY_END) => hi,
                    _ => return EventResponse::Ignored,
                };
                if self.move_thumb(thumb, target) {
                    self.release();
                }
                EventResponse::Consumed
            }
        }
    }
}
