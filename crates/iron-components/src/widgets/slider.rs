//! # Material 3 Expressive slider
//!
//! Continuous or discrete (steps with ticks), range with clamp, keyboard
//! (arrows, PageUp/PageDown, Home/End), drag with pointer capture,
//! value label during the drag and `on_change`. Expressive look: 16 dp
//! track, 4 × 44 dp vertical bar handle and 6 dp gap in the track.

use iron_controls::widget_kit::expressive_support::baseline_offset;
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::color::{Argb, DynamicScheme};

use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibleNode, AccessibleOrientation, AccessibleRange,
};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::NumberFormat;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::{
    disabled_container_with, disabled_content_with, key_code, shape, styled_text_width,
    InteractionFlags, KEY_DOWN, KEY_END, KEY_HOME, KEY_LEFT, KEY_PAGE_DOWN, KEY_PAGE_UP, KEY_RIGHT,
    KEY_UP,
};

/// Height of the slider track, in dp.
pub const SLIDER_TRACK_HEIGHT: f32 = 16.0;
/// Width of the handle at rest, in dp.
pub const SLIDER_HANDLE_WIDTH: f32 = 4.0;
/// Width of the handle when pressed, in dp.
pub const SLIDER_HANDLE_PRESSED_WIDTH: f32 = 2.0;
/// Height of the handle, in dp.
pub const SLIDER_HANDLE_HEIGHT: f32 = 44.0;

/// Handle width for the idle or pressed/dragged state (shared by paint and focus).
fn handle_width_for(pressed: bool) -> f32 {
    if pressed {
        SLIDER_HANDLE_PRESSED_WIDTH
    } else {
        SLIDER_HANDLE_WIDTH
    }
}
/// Gap between the track and the handle, in dp.
pub const SLIDER_TRACK_GAP: f32 = 6.0;
const STOP_INDICATOR: f32 = 4.0;
const LABEL_HEIGHT: f32 = 44.0;
const LABEL_MIN_WIDTH: f32 = 48.0;

/// Default length of the vertical slider (main axis), in dp.
pub const SLIDER_VERTICAL_LENGTH: f32 = 200.0;

pub(crate) type Formatter = Rc<dyn Fn(f32) -> String>;

/// Slider axis. When vertical, the minimum is at the bottom and Up increases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum SliderOrientation {
    #[default]
    /// Horizontal orientation.
    Horizontal,
    /// Vertical orientation.
    Vertical,
}

/// Track geometry on both axes. `d` is the distance from the start of the
/// track (left when horizontal, bottom when vertical).
#[derive(Debug, Clone, Copy)]
pub(crate) struct TrackAxis {
    rect: LayoutRect,
    vertical: bool,
    /// Horizontal mirrored (RTL): the start of the track is at the
    /// right edge. Only applies to the horizontal axis.
    mirrored: bool,
}

impl TrackAxis {
    pub(crate) fn new(rect: LayoutRect, orientation: SliderOrientation) -> Self {
        Self {
            rect,
            vertical: orientation == SliderOrientation::Vertical,
            mirrored: false,
        }
    }

    /// Turns on horizontal mirroring (no effect when vertical).
    pub(crate) fn mirrored(mut self, on: bool) -> Self {
        self.mirrored = on && !self.vertical;
        self
    }

    pub(crate) fn length(&self) -> f32 {
        if self.vertical {
            self.rect.height
        } else {
            self.rect.width
        }
    }

    /// Distances along which the center of the handle (and each tick) travels.
    pub(crate) fn travel(&self) -> (f32, f32) {
        let inset = SLIDER_TRACK_HEIGHT * 0.5;
        (inset, (self.length() - inset).max(inset))
    }

    pub(crate) fn dist_of(&self, t: f32) -> f32 {
        let (a, b) = self.travel();
        a + (b - a) * t
    }

    /// Fraction (0 at the start) under the point, limited to the track.
    pub(crate) fn t_at(&self, x: f32, y: f32) -> f32 {
        let d = if self.vertical {
            self.rect.y + self.rect.height - y
        } else if self.mirrored {
            self.rect.x + self.rect.width - x
        } else {
            x - self.rect.x
        };
        let (a, b) = self.travel();
        if b > a {
            ((d - a) / (b - a)).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Center point (x, y) at distance `d`.
    pub(crate) fn point(&self, d: f32) -> (f32, f32) {
        if self.vertical {
            (
                self.rect.x + self.rect.width * 0.5,
                self.rect.y + self.rect.height - d,
            )
        } else {
            let x = if self.mirrored {
                self.rect.x + self.rect.width - d
            } else {
                self.rect.x + d
            };
            (x, self.rect.y + self.rect.height * 0.5)
        }
    }

    /// Bar between `d0` and `d1` on the axis, with `thickness` on the cross axis.
    pub(crate) fn bar(&self, d0: f32, d1: f32, thickness: f32) -> LayoutRect {
        let (lo, hi) = (d0.min(d1), d0.max(d1));
        if self.vertical {
            LayoutRect::new(
                self.rect.x + (self.rect.width - thickness) * 0.5,
                self.rect.y + self.rect.height - hi,
                thickness,
                hi - lo,
            )
        } else {
            let x = if self.mirrored {
                self.rect.x + self.rect.width - hi
            } else {
                self.rect.x + lo
            };
            LayoutRect::new(
                x,
                self.rect.y + (self.rect.height - thickness) * 0.5,
                hi - lo,
                thickness,
            )
        }
    }

    /// Radii [tl, tr, br, bl] with `start` on the start side and `end` on the end side.
    pub(crate) fn radii(&self, start: f32, end: f32) -> [f32; 4] {
        if self.vertical {
            [end, end, start, start]
        } else if self.mirrored {
            [end, start, start, end]
        } else {
            [start, end, end, start]
        }
    }

    /// Value label: above the handle when horizontal, beside it when vertical.
    pub(crate) fn label_rect(&self, d: f32, width: f32) -> LayoutRect {
        let (cx, cy) = self.point(d);
        if self.vertical {
            LayoutRect::new(
                cx + SLIDER_HANDLE_HEIGHT * 0.5 + 4.0,
                cy - LABEL_HEIGHT * 0.5,
                width,
                LABEL_HEIGHT,
            )
        } else {
            LayoutRect::new(
                cx - width * 0.5,
                cy - SLIDER_HANDLE_HEIGHT * 0.5 - 4.0 - LABEL_HEIGHT,
                width,
                LABEL_HEIGHT,
            )
        }
    }
}

/// Common painting of the Expressive track on both axes: segments with
/// gaps at the handles, stop indicators and the bar handles.
pub(crate) struct TrackPaint<'a> {
    pub axis: TrackAxis,
    pub clip: LayoutRect,
    /// (distance, width) of each handle, in ascending order.
    pub handles: &'a [(f32, f32)],
    /// Active span, in distances.
    pub active: (f32, f32),
    pub steps: u32,
    pub colors: &'a SliderColors,
    /// Corner where two segments meet (theme `Minimal`).
    pub inside: f32,
}

impl TrackPaint<'_> {
    pub(crate) fn paint(&self, out: &mut Vec<GpuPrimitiveInstance>) {
        let axis = self.axis;
        let c = self.colors;
        let none = Argb::TRANSPARENT;
        let length = axis.length();
        let outer = SLIDER_TRACK_HEIGHT * 0.5;
        let in_gap = |d: f32| {
            self.handles.iter().any(|(h, w)| {
                d > h - w * 0.5 - SLIDER_TRACK_GAP && d < h + w * 0.5 + SLIDER_TRACK_GAP
            })
        };
        let in_active = |d: f32| d >= self.active.0 && d <= self.active.1;
        let segment = |from: f32, to: f32, out: &mut Vec<GpuPrimitiveInstance>| {
            if to > from {
                let start = if from <= 0.0 { outer } else { self.inside };
                let end = if to >= length { outer } else { self.inside };
                let color = if in_active((from + to) * 0.5) {
                    c.active
                } else {
                    c.inactive
                };
                out.push(shape(
                    axis.bar(from, to, SLIDER_TRACK_HEIGHT),
                    self.clip,
                    axis.radii(start, end),
                    color,
                    none,
                    0.0,
                ));
            }
        };
        let mut cursor = 0.0_f32;
        for (h, w) in self.handles {
            segment(cursor, h - w * 0.5 - SLIDER_TRACK_GAP, out);
            cursor = h + w * 0.5 + SLIDER_TRACK_GAP;
        }
        segment(cursor, length, out);
        let dot = |d: f32, color: Argb, out: &mut Vec<GpuPrimitiveInstance>| {
            out.push(shape(
                axis.bar(
                    d - STOP_INDICATOR * 0.5,
                    d + STOP_INDICATOR * 0.5,
                    STOP_INDICATOR,
                ),
                self.clip,
                [STOP_INDICATOR * 0.5; 4],
                color,
                none,
                0.0,
            ));
        };
        if self.steps > 0 {
            let count = self.steps + 2;
            for i in 0..count {
                let d = axis.dist_of(i as f32 / (count - 1) as f32);
                if in_gap(d) {
                    continue;
                }
                let color = if in_active(d) {
                    c.tick_active
                } else {
                    c.tick_inactive
                };
                dot(d, color, out);
            }
        } else {
            let (a, b) = axis.travel();
            for d in [a, b] {
                if !in_gap(d) && !in_active(d) {
                    dot(d, c.active, out);
                }
            }
        }
        for (h, w) in self.handles {
            out.push(shape(
                axis.bar(h - w * 0.5, h + w * 0.5, SLIDER_HANDLE_HEIGHT),
                self.clip,
                [w * 0.5; 4],
                c.handle,
                none,
                0.0,
            ));
        }
    }
}

/// Horizontal slider. `on_change` fires once per distinct value produced by
/// pointer, keyboard or assistive input; `set_value` is silent.
pub struct Md3Slider {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Widget id of the slider.
    pub id: WidgetId,
    // The name and the disabled state are private and changed through
    // setters that mark, so the paint can be retained.
    name: String,
    disabled: bool,
    /// Accessible description of the slider.
    accessible_description: Option<String>,
    value: f32,
    min: f32,
    max: f32,
    steps: u32,
    dragging: bool,
    flags: InteractionFlags,
    on_change: Option<Rc<dyn Fn(f32)>>,
    /// End of a drag or confirmation by the keyboard.
    on_release: Option<Rc<dyn Fn(f32)>>,
    orientation: SliderOrientation,
    formatter: Option<Formatter>,
    /// Numeric format of the label when there is no `formatter`.
    number_format: Option<NumberFormat>,
    /// Reactive sources (None = fixed); `value_bind` is two-way.
    value_bind: Option<Bind<f32>>,
    disabled_bind: Option<Bind<bool>>,
    /// Retained layout (the sheet is a single node; value and state are paint only).
    retained: Retained,
    /// Text direction of the last layout (horizontal mirrored in RTL).
    rtl: bool,
}

impl std::fmt::Debug for Md3Slider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Slider")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("value", &self.value)
            .field("min", &self.min)
            .field("max", &self.max)
            .field("steps", &self.steps)
            .field("dragging", &self.dragging)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Md3Slider {
    /// Continuous slider over `min..=max` (swapped if reversed; non-finite
    /// bounds fall back to 0..=1). `name` is the accessible name.
    /// `value` is a number or a graph `Signal<f32>`/`Computed` (a writable
    /// signal also receives the user's changes).
    pub fn new(name: impl Into<String>, min: f32, max: f32, value: impl Into<Prop<f32>>) -> Self {
        let (value, value_bind) = value.into().into_parts();
        let (mut min, mut max) = if min.is_finite() && max.is_finite() {
            (min, max)
        } else {
            (0.0, 1.0)
        };
        if min > max {
            std::mem::swap(&mut min, &mut max);
        }
        let retained = Retained::new();
        let value_bind = value_bind.map(|b| b.marking(retained.handle(), Dirty::PAINT));
        let mut slider = Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            name: name.into(),
            disabled: false,
            accessible_description: None,
            value: min,
            min,
            max,
            steps: 0,
            dragging: false,
            flags: InteractionFlags::default(),
            on_change: None,
            on_release: None,
            orientation: SliderOrientation::Horizontal,
            formatter: None,
            number_format: None,
            value_bind,
            disabled_bind: None,
            retained,
            rtl: false,
        };
        slider.value = slider.snap(value);
        slider
    }

    with_id_builder!();

    /// Discrete slider: `steps` intermediate stops between the ends, as in
    /// Compose (`steps = 4` over 0..=100 gives 0, 20, 40, 60, 80, 100).
    pub fn with_steps(mut self, steps: u32) -> Self {
        self.steps = steps;
        self.value = self.snap(self.value);
        self.retained.mark(Dirty::ALL);
        self
    }

    with_disabled_prop_builder!(
        /// Sets whether the control is disabled (builder).
        bind_mark Dirty::PAINT, mark Dirty::PAINT
    );

    /// Sets the callback called with the new value (builder).
    pub fn with_on_change(mut self, callback: impl Fn(f32) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Accessible description, read after the name (for example the
    /// supporting text of a settings row). Not painted.
    pub fn with_accessible_description(mut self, description: impl Into<String>) -> Self {
        let description = description.into();
        self.accessible_description = (!description.is_empty()).then_some(description);
        self
    }

    /// Called once when a drag is released (with the final
    /// value) and on every change confirmed by the keyboard or by assistive
    /// technology. `on_change` keeps being called on every intermediate value.
    pub fn with_on_release(mut self, callback: impl Fn(f32) + 'static) -> Self {
        self.on_release = Some(Rc::new(callback));
        self
    }

    /// Slider axis. When vertical, the minimum is at the bottom, Up and
    /// Right increase, and the value label appears beside the handle.
    pub fn with_orientation(mut self, orientation: SliderOrientation) -> Self {
        self.orientation = orientation;
        self.retained.mark(Dirty::ALL);
        self
    }

    /// Orientation of the control.
    pub fn orientation(&self) -> SliderOrientation {
        self.orientation
    }

    /// Text of the value label and of the accessible value.
    pub fn with_value_formatter(mut self, format: impl Fn(f32) -> String + 'static) -> Self {
        self.formatter = Some(Rc::new(format));
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self
    }

    /// Label and accessible value through the core [`NumberFormat`]
    /// (separators, decimal places, locale affixes). `with_value_formatter` takes
    /// precedence when both are present.
    pub fn with_number_format(mut self, format: NumberFormat) -> Self {
        self.number_format = Some(format);
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self
    }

    /// Effective numeric format when there is no `formatter`: the injected one or the
    /// default (integer on wide or discrete ranges, two decimal places otherwise).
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

    /// Current value.
    pub fn value(&self) -> f32 {
        self.value
    }

    /// Range of values (minimum, maximum).
    pub fn range(&self) -> (f32, f32) {
        (self.min, self.max)
    }

    /// Number of discrete steps of the control.
    pub fn steps(&self) -> u32 {
        self.steps
    }

    /// Indicates whether the user is dragging the handle.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Programmatic change (clamped and snapped); does not invoke `on_change`.
    pub fn set_value(&mut self, value: f32) {
        self.value = self.snap(value);
        self.retained.mark(Dirty::PAINT);
        if let Some(bind) = &self.value_bind {
            bind.write(self.value);
        }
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

    /// Indicates whether the control is disabled.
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

    /// Applies pending changes of reactive properties; true when something changed.
    fn sync_props(&mut self) -> bool {
        let mut changed = Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        if let Some(value) = self.value_bind.as_ref().and_then(Bind::take) {
            let next = self.snap(value);
            if (next - self.value).abs() > f32::EPSILON {
                self.value = next;
                changed = true;
            }
        }
        changed
    }

    /// Current value formatted as text.
    pub fn formatted_value(&self) -> String {
        match &self.formatter {
            Some(format) => format(self.value),
            None => self.number_format().format(f64::from(self.value)),
        }
    }

    fn step_size(&self) -> Option<f32> {
        (self.steps > 0).then(|| (self.max - self.min) / (self.steps as f32 + 1.0))
    }

    fn snap(&self, value: f32) -> f32 {
        if !value.is_finite() {
            return self.value.clamp(self.min, self.max);
        }
        let value = value.clamp(self.min, self.max);
        match self.step_size() {
            Some(step) if step > 0.0 => {
                (self.min + ((value - self.min) / step).round() * step).clamp(self.min, self.max)
            }
            _ => value,
        }
    }

    /// Normalized position of the current value (0 at `min`).
    pub fn fraction(&self) -> f32 {
        if self.max > self.min {
            ((self.value - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Horizontal span on which the handle center (and every tick) travels:
    /// the track inset by half its height, so the ends keep their round cap.
    pub fn track_span(&self, rect: LayoutRect) -> (f32, f32) {
        let inset = SLIDER_TRACK_HEIGHT * 0.5;
        let left = rect.x + inset;
        (left, (rect.x + rect.width - inset).max(left))
    }

    /// Center x of the handle for the current value.
    pub fn handle_x(&self, rect: LayoutRect) -> f32 {
        let (left, right) = self.track_span(rect);
        left + (right - left) * self.horizontal_fraction()
    }

    /// Fraction on the horizontal axis, mirrored in RTL (minimum on the right).
    fn horizontal_fraction(&self) -> f32 {
        if self.mirrored() {
            1.0 - self.fraction()
        } else {
            self.fraction()
        }
    }

    /// Horizontal mirroring active (RTL and horizontal axis).
    fn mirrored(&self) -> bool {
        self.rtl && self.orientation == SliderOrientation::Horizontal
    }

    /// Center (x, y) of the handle on both axes.
    pub fn handle_center(&self, rect: LayoutRect) -> (f32, f32) {
        let axis = TrackAxis::new(rect, self.orientation).mirrored(self.mirrored());
        axis.point(axis.dist_of(self.fraction()))
    }

    /// Rectangle of the value label shown above the handle while dragging
    /// (beside it when vertical).
    pub fn value_label_rect(&self, rect: LayoutRect) -> LayoutRect {
        let style = self.metrics.type_style(TypeRole::LabelMedium);
        let width =
            (styled_text_width(&self.formatted_value(), &style) + 24.0).max(LABEL_MIN_WIDTH);
        if self.orientation == SliderOrientation::Vertical {
            let axis = TrackAxis::new(rect, self.orientation);
            return axis.label_rect(axis.dist_of(self.fraction()), width);
        }
        let handle_top = rect.y + (rect.height - SLIDER_HANDLE_HEIGHT) * 0.5;
        LayoutRect::new(
            self.handle_x(rect) - width * 0.5,
            handle_top - 4.0 - LABEL_HEIGHT,
            width,
            LABEL_HEIGHT,
        )
    }

    /// Confirmation (keyboard or assistive technology): changes and notifies `on_release`.
    fn commit_and_release(&mut self, value: f32) -> EventResponse {
        let before = self.value;
        let response = self.commit(value);
        if (self.value - before).abs() > f32::EPSILON {
            if let Some(cb) = &self.on_release {
                cb(self.value);
            }
        }
        response
    }

    fn commit(&mut self, value: f32) -> EventResponse {
        let next = self.snap(value);
        if (next - self.value).abs() > f32::EPSILON {
            self.value = next;
            self.retained.mark(Dirty::PAINT);
            if let Some(bind) = &self.value_bind {
                bind.write(next);
            }
            if let Some(cb) = &self.on_change {
                cb(next);
            }
        }
        EventResponse::Consumed
    }

    fn value_at_point(&self, rect: LayoutRect, x: f32, y: f32) -> f32 {
        if self.orientation == SliderOrientation::Vertical {
            let t = TrackAxis::new(rect, self.orientation).t_at(x, y);
            return self.min + (self.max - self.min) * t;
        }
        self.value_at(rect, x)
    }

    fn value_at(&self, rect: LayoutRect, x: f32) -> f32 {
        let (left, right) = self.track_span(rect);
        let mut t = if right > left {
            ((x - left) / (right - left)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if self.mirrored() {
            t = 1.0 - t;
        }
        self.min + (self.max - self.min) * t
    }

    fn keyboard_delta(&self, page: bool) -> f32 {
        match self.step_size() {
            Some(step) if page => step * ((self.steps as f32 + 1.0) / 10.0).round().max(1.0),
            Some(step) => step,
            None if page => (self.max - self.min) / 10.0,
            None => (self.max - self.min) / 100.0,
        }
    }

    fn colors(
        &self,
        s: &DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
    ) -> SliderColors {
        slider_colors(self.disabled, s, levels)
    }
}

pub(crate) fn slider_colors(
    disabled: bool,
    s: &DynamicScheme,
    levels: &md3_design::tokens::StateLayerOpacity,
) -> SliderColors {
    {
        if disabled {
            SliderColors {
                active: disabled_content_with(s.on_surface, levels),
                inactive: disabled_container_with(s.on_surface, levels),
                handle: disabled_content_with(s.on_surface, levels),
                tick_active: s.inverse_on_surface,
                tick_inactive: disabled_content_with(s.on_surface, levels),
            }
        } else {
            SliderColors {
                active: s.primary,
                inactive: s.secondary_container,
                handle: s.primary,
                tick_active: s.on_primary,
                tick_inactive: s.on_secondary_container,
            }
        }
    }
}

pub(crate) struct SliderColors {
    pub active: Argb,
    pub inactive: Argb,
    pub handle: Argb,
    pub tick_active: Argb,
    pub tick_inactive: Argb,
}

/// Vertical slider box (touch target thickness, fixed length).
pub(crate) fn vertical_style(
    thickness: f32,
    metrics: &iron_engine_core::core::metrics::UiMetrics,
) -> FlexDivStyle {
    let length = SLIDER_VERTICAL_LENGTH.max(metrics.components().touch_target * 2.0);
    let mut style = FlexDivStyle::row()
        .with_width(CssValue::Dp(thickness))
        .with_height(CssValue::Dp(length));
    style.min_width = CssValue::Dp(thickness);
    style.min_height = CssValue::Dp(length);
    style.flex_shrink = 0.0;
    style
}

impl Widget for Md3Slider {
    fn id(&self) -> WidgetId {
        self.id
    }

    iron_engine_core::retained_leaf!(retained);
    /// The slider paints again on every painted frame. Its setters
    /// mark, but copying a retained paint of four shapes costs
    /// more than drawing them: measured on 200 sliders, a hover took about
    /// 1.1 µs longer with the paint retained.
    fn retains_paint(&self) -> bool {
        false
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.sync_props();
        self.metrics = ctx.ui_metrics;
        self.rtl = ctx.is_rtl();
        let height = SLIDER_HANDLE_HEIGHT.max(self.metrics.components().touch_target);
        let style = if self.orientation == SliderOrientation::Vertical {
            vertical_style(height, &self.metrics)
        } else {
            let mut style = FlexDivStyle::row()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Dp(height));
            style.min_width = CssValue::Dp(self.metrics.components().touch_target * 2.0);
            style.min_height = CssValue::Dp(height);
            style.flex_shrink = 0.0;
            style
        };
        let key = 0;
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
        let c = self.colors(theme.scheme(), &theme.state_layers());
        let inside = theme
            .tokens()
            .shape
            .radius(md3_design::tokens::CornerRole::Minimal, 0.0);
        let handle_w = handle_width_for(self.dragging || self.flags.pressed);
        if self.orientation == SliderOrientation::Vertical {
            let axis = TrackAxis::new(rect, self.orientation);
            let d = axis.dist_of(self.fraction());
            TrackPaint {
                axis,
                clip,
                handles: &[(d, handle_w)],
                active: (0.0, d),
                steps: self.steps,
                colors: &c,
                inside,
            }
            .paint(out);
            return;
        }
        let (left, right) = (rect.x, rect.x + rect.width);
        let mark_span = self.track_span(rect);
        let cy = rect.y + rect.height * 0.5;
        let track_y = cy - SLIDER_TRACK_HEIGHT * 0.5;
        let outer = SLIDER_TRACK_HEIGHT * 0.5;
        let hx = self.handle_x(rect);
        let gap_left = hx - handle_w * 0.5 - SLIDER_TRACK_GAP;
        let gap_right = hx + handle_w * 0.5 + SLIDER_TRACK_GAP;
        let none = Argb::TRANSPARENT;
        // In RTL the active segment is to the right of the handle.
        let mirrored = self.mirrored();
        let (left_color, right_color) = if mirrored {
            (c.inactive, c.active)
        } else {
            (c.active, c.inactive)
        };
        if gap_left > left {
            let r = LayoutRect::new(left, track_y, gap_left - left, SLIDER_TRACK_HEIGHT);
            let radii = [outer, inside, inside, outer];
            out.push(shape(r, clip, radii, left_color, none, 0.0));
        }
        if right > gap_right {
            let r = LayoutRect::new(gap_right, track_y, right - gap_right, SLIDER_TRACK_HEIGHT);
            let radii = [inside, outer, outer, inside];
            out.push(shape(r, clip, radii, right_color, none, 0.0));
        }
        let dot = |x: f32, color: Argb| {
            shape(
                LayoutRect::new(
                    x - STOP_INDICATOR * 0.5,
                    cy - STOP_INDICATOR * 0.5,
                    STOP_INDICATOR,
                    STOP_INDICATOR,
                ),
                clip,
                [STOP_INDICATOR * 0.5; 4],
                color,
                none,
                0.0,
            )
        };
        // Marks sit at the handle positions, inside the round caps.
        if self.steps > 0 {
            let count = self.steps + 2;
            for i in 0..count {
                let t = i as f32 / (count - 1) as f32;
                let x = mark_span.0 + (mark_span.1 - mark_span.0) * t;
                if x > gap_left && x < gap_right {
                    continue;
                }
                let before_handle = if mirrored { x > hx } else { x < hx };
                let color = if before_handle {
                    c.tick_active
                } else {
                    c.tick_inactive
                };
                out.push(dot(x, color));
            }
        } else if mark_span.1 > gap_right {
            out.push(dot(mark_span.1, c.active));
        }
        let handle = LayoutRect::new(
            hx - handle_w * 0.5,
            cy - SLIDER_HANDLE_HEIGHT * 0.5,
            handle_w,
            SLIDER_HANDLE_HEIGHT,
        );
        out.push(shape(
            handle,
            clip,
            [handle_w * 0.5; 4],
            c.handle,
            none,
            0.0,
        ));
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if !self.dragging {
            return;
        }
        let s = theme.scheme();
        let label = self.value_label_rect(rect);
        out.push(shape(
            label,
            clip,
            [LABEL_HEIGHT * 0.5; 4],
            s.inverse_surface,
            Argb::TRANSPARENT,
            0.0,
        ));
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.dragging {
            return;
        }
        let style = self.metrics.type_style(TypeRole::LabelMedium);
        let text = self.formatted_value();
        let label = self.value_label_rect(rect);
        let x = label.x + (label.width - styled_text_width(&text, &style)) * 0.5;
        out.push(TextDrawCommand::styled(
            text,
            x,
            label.y + label.height * 0.5 + baseline_offset(style.size),
            &style,
            theme.scheme().inverse_on_surface.to_linear_f32_rgba(),
            clip.intersect(label).to_array(),
        ));
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Drag, focus and press change the paint; an ignored event
        // (a move that is not a drag and changes no hover) marks nothing.
        let response = 'respond: {
            let inside = rect.contains_point(event.client_x, event.client_y);
            if !self.disabled {
                match event.kind {
                    DomEventKind::PointerDown { x, y, .. } if inside => {
                        self.dragging = true;
                        self.flags.pressed = true;
                        break 'respond self.commit(self.value_at_point(rect, x, y));
                    }
                    DomEventKind::PointerMove { x, y } if self.dragging => {
                        break 'respond self.commit(self.value_at_point(rect, x, y));
                    }
                    DomEventKind::PointerUp { .. } if self.dragging => {
                        self.dragging = false;
                        self.flags.pressed = false;
                        if let Some(cb) = &self.on_release {
                            cb(self.value);
                        }
                        break 'respond EventResponse::Consumed;
                    }
                    DomEventKind::Click if inside => break 'respond EventResponse::Consumed,
                    DomEventKind::PointerCancel | DomEventKind::Blur => self.dragging = false,
                    _ => {}
                }
            }
            if let Some(response) = self.flags.handle(event, rect, self.disabled) {
                break 'respond response;
            }
            if self.disabled {
                break 'respond EventResponse::Ignored;
            }
            if let DomEventKind::AccessibilitySetValue(text) = &event.kind {
                break 'respond match text.trim().parse::<f32>() {
                    Ok(v) => self.commit_and_release(v),
                    Err(_) => EventResponse::Ignored,
                };
            }
            // In RTL, Right decreases and Left increases (horizontal).
            let (right_key, left_key) = if self.mirrored() {
                (KEY_LEFT, KEY_RIGHT)
            } else {
                (KEY_RIGHT, KEY_LEFT)
            };
            let target = match key_code(event) {
                Some(k) if k == right_key || k == KEY_UP => self.value + self.keyboard_delta(false),
                Some(k) if k == left_key || k == KEY_DOWN => {
                    self.value - self.keyboard_delta(false)
                }
                Some(KEY_PAGE_UP) => self.value + self.keyboard_delta(true),
                Some(KEY_PAGE_DOWN) => self.value - self.keyboard_delta(true),
                Some(KEY_HOME) => self.min,
                Some(KEY_END) => self.max,
                _ => break 'respond EventResponse::Ignored,
            };
            self.commit_and_release(target)
        };
        if response != EventResponse::Ignored {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.dragging.then_some(self.id)
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // The focus ring follows the painted handle (a pill of the handle width).
        let w = handle_width_for(self.dragging || self.flags.pressed);
        let handle = if self.orientation == SliderOrientation::Vertical {
            let axis = TrackAxis::new(rect, self.orientation);
            let d = axis.dist_of(self.fraction());
            axis.bar(d - w * 0.5, d + w * 0.5, SLIDER_HANDLE_HEIGHT)
        } else {
            LayoutRect::new(
                self.handle_x(rect) - w * 0.5,
                rect.y + (rect.height - SLIDER_HANDLE_HEIGHT) * 0.5,
                w,
                SLIDER_HANDLE_HEIGHT,
            )
        };
        iron_engine_core::core::widget::FocusRing::Shape {
            rect: handle,
            radii: [w * 0.5; 4],
        }
    }

    fn tick(&mut self, _dt: f32) -> bool {
        self.sync_props()
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.value_bind.as_ref(), &wake);
        Bind::wake(self.disabled_bind.as_ref(), &wake);
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut range = AccessibleRange::new(self.value as f64, self.min as f64, self.max as f64);
        if self.steps > 0 {
            range = range.with_step(((self.max - self.min) / (self.steps + 1) as f32) as f64);
        }
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Slider, rect)
                .with_orientation(match self.orientation {
                    SliderOrientation::Horizontal => AccessibleOrientation::Horizontal,
                    SliderOrientation::Vertical => AccessibleOrientation::Vertical,
                })
                .with_label(self.name.clone())
                .with_value(self.formatted_value())
                .with_description(self.accessible_description.clone())
                .with_range(range)
                .with_focusable(!self.disabled)
                .with_focused(self.flags.focused && !self.disabled)
                .with_disabled(self.disabled),
        )
    }
}
