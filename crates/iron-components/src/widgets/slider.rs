//! # Material 3 Expressive slider
//!
//! Continuous or discrete (steps with ticks), range with clamp, keyboard
//! (arrows, PageUp/PageDown, Home/End), drag with pointer capture,
//! value label (while dragging by default; see [`SliderValueLabel`]) and
//! `on_change`. Expressive look: 16 dp track, 4 × 44 dp vertical bar handle
//! and 6 dp gap in the track; the sizes come from the theme's
//! [`SliderMetrics`] (`ComponentMetrics::slider`).
//!
//! Colors come from three style slots, each with its state patches:
//! `StyleSlot::Slider` (the handle; the content color of a state is the
//! active track), `StyleSlot::SliderTrack` (the inactive track) and
//! `StyleSlot::SliderTick` (tick marks and stop indicators).

use iron_controls::widget_kit::callback::Callback;
use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_controls::widget_kit::held_lens::HeldLens;
use iron_controls::widget_kit::interaction_events::InteractionEvents;
use std::rc::Rc;

use iron_controls::widget_kit::state_fade::{StateFade, StateMix};
use iron_controls::widget_kit::style::{resolve, OwnLook, StyleOverride, VariantMode};
use iron_engine_core::layout::NodeId;
use md3_design::app_style::{InteractionState, ResolvedSlot, StyleSlot};
use md3_design::color::Argb;
use md3_design::tokens::{CornerRadius4, Elevation};
use md3_design::SliderMetrics;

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

/// Gap between the track and the handle, in dp.
pub const SLIDER_TRACK_GAP: f32 = 6.0;
const STOP_INDICATOR: f32 = 4.0;
const LABEL_HEIGHT: f32 = 44.0;
const LABEL_MIN_WIDTH: f32 = 48.0;

/// Default length of the vertical slider (main axis), in dp.
pub const SLIDER_VERTICAL_LENGTH: f32 = 200.0;

pub(crate) type Formatter = Rc<dyn Fn(f32) -> String>;

/// When a slider shows its tick marks and stop indicators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum SliderTicks {
    /// A tick at every step of a discrete slider; a continuous one shows a
    /// stop indicator at each end the inactive track reaches.
    #[default]
    Auto,
    /// No tick and no stop indicator.
    Hidden,
    /// As [`Self::Auto`], and a continuous slider also shows the stop
    /// indicator of an end the active track covers.
    Always,
}

/// When a slider shows the label with its value next to the handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum SliderValueLabel {
    /// While the handle is dragged.
    #[default]
    WhileDragging,
    /// All the time.
    Always,
    /// While the slider has the focus or the handle is dragged.
    OnFocus,
    /// Never.
    Never,
}

impl SliderValueLabel {
    /// Whether the label shows for a handle that is `dragged` or `focused`.
    pub fn shows(self, dragged: bool, focused: bool) -> bool {
        match self {
            Self::WhileDragging => dragged,
            Self::Always => true,
            Self::OnFocus => dragged || focused,
            Self::Never => false,
        }
    }
}

/// What the slider and the range slider show besides the track and the
/// handles: the tick marks and the value label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct SliderDisplay {
    pub ticks: SliderTicks,
    pub value_label: SliderValueLabel,
}

/// `with_ticks`, `set_ticks`, `ticks`, `with_value_label`,
/// `set_value_label` and `value_label`, the same on the slider and the range
/// slider. The component keeps a [`SliderDisplay`] in `self.display` and a
/// `Retained` in `self.retained`.
macro_rules! slider_display_builders {
    () => {
        /// When the tick marks and stop indicators show (default
        /// [`SliderTicks::Auto`](crate::widgets::slider::SliderTicks::Auto)).
        #[must_use]
        pub fn with_ticks(mut self, ticks: $crate::widgets::slider::SliderTicks) -> Self {
            self.display.ticks = ticks;
            self.retained
                .mark(::iron_engine_core::core::dirty::Dirty::PAINT);
            self
        }

        /// Changes when the tick marks and stop indicators show, and marks
        /// the slider for paint, but only if it changed.
        pub fn set_ticks(&mut self, ticks: $crate::widgets::slider::SliderTicks) {
            if self.display.ticks != ticks {
                self.display.ticks = ticks;
                self.retained
                    .mark(::iron_engine_core::core::dirty::Dirty::PAINT);
            }
        }

        /// When the tick marks and stop indicators show.
        pub fn ticks(&self) -> $crate::widgets::slider::SliderTicks {
            self.display.ticks
        }

        /// When the value label shows next to the handle (default
        /// [`SliderValueLabel::WhileDragging`](crate::widgets::slider::SliderValueLabel::WhileDragging)).
        #[must_use]
        pub fn with_value_label(
            mut self,
            label: $crate::widgets::slider::SliderValueLabel,
        ) -> Self {
            self.display.value_label = label;
            self.retained.mark(
                ::iron_engine_core::core::dirty::Dirty::PAINT
                    | ::iron_engine_core::core::dirty::Dirty::TEXT,
            );
            self
        }

        /// Changes when the value label shows next to the handle, and marks
        /// the slider for paint (the label and its text), but only if it
        /// changed.
        pub fn set_value_label(&mut self, label: $crate::widgets::slider::SliderValueLabel) {
            if self.display.value_label != label {
                self.display.value_label = label;
                self.retained.mark(
                    ::iron_engine_core::core::dirty::Dirty::PAINT
                        | ::iron_engine_core::core::dirty::Dirty::TEXT,
                );
            }
        }

        /// When the value label shows next to the handle.
        pub fn value_label(&self) -> $crate::widgets::slider::SliderValueLabel {
            self.display.value_label
        }
    };
}
pub(crate) use slider_display_builders;

/// The state styles of the inactive track (`StyleSlot::SliderTrack`) and of
/// the tick marks (`StyleSlot::SliderTick`). Both follow the interaction
/// state the handle follows; neither has an instance style.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct PartFades {
    track: StateFade,
    tick: StateFade,
}

impl PartFades {
    /// Call from `layout`; see [`StateFade::sync`]. `true` when the presence
    /// of state patches changed.
    pub(crate) fn sync(&mut self, ctx: &CssContext, state: impl Fn() -> InteractionState) -> bool {
        let track = self
            .track
            .sync(StyleSlot::SliderTrack, &StyleOverride::NONE, ctx, &state);
        let tick = self
            .tick
            .sync(StyleSlot::SliderTick, &StyleOverride::NONE, ctx, &state);
        track || tick
    }

    /// Whether either slot has state patches.
    pub(crate) fn is_styled(&self) -> bool {
        self.track.is_styled() || self.tick.is_styled()
    }

    /// Call from `tick`; `true` while a style is changing.
    pub(crate) fn tick(&mut self, state: InteractionState, dt: f32) -> bool {
        let track = self.track.tick(|| state, dt);
        let tick = self.tick.tick(|| state, dt);
        track || tick
    }

    /// See [`StateFade::set_reduced_motion`].
    pub(crate) fn set_reduced_motion(&mut self, reduced: bool) {
        self.track.set_reduced_motion(reduced);
        self.tick.set_reduced_motion(reduced);
    }

    /// The mixes of the track and of the ticks to paint.
    pub(crate) fn mixes(
        &self,
        theme: &ThemeManager,
        geometry: SliderMetrics,
        state: impl Fn() -> InteractionState,
    ) -> (StateMix, StateMix) {
        let none = &StyleOverride::NONE;
        (
            self.track.mix(
                theme,
                StyleSlot::SliderTrack,
                none,
                geometry.track_height,
                &state,
            ),
            self.tick
                .mix(theme, StyleSlot::SliderTick, none, STOP_INDICATOR, &state),
        )
    }
}

/// The value label of a handle at distance `d` on `axis`: its box, from the
/// width of `text`.
pub(crate) fn value_label_box(
    axis: &TrackAxis,
    metrics: &iron_engine_core::core::metrics::UiMetrics,
    d: f32,
    text: &str,
) -> LayoutRect {
    let style = metrics.type_style(TypeRole::LabelMedium);
    let width = (styled_text_width(text, &style) + 24.0).max(LABEL_MIN_WIDTH);
    axis.label_rect(d, width)
}

/// Paints the container of a value label on `label`.
pub(crate) fn paint_value_label(
    label: LayoutRect,
    clip: LayoutRect,
    theme: &ThemeManager,
    out: &mut Vec<GpuPrimitiveInstance>,
) {
    out.push(shape(
        label,
        clip,
        [LABEL_HEIGHT * 0.5; 4],
        theme.scheme().inverse_surface,
        Argb::TRANSPARENT,
        0.0,
    ));
}

/// Draws `text` centered in the value label `label`.
pub(crate) fn paint_value_label_text(
    metrics: &iron_engine_core::core::metrics::UiMetrics,
    text: String,
    label: LayoutRect,
    clip: LayoutRect,
    theme: &ThemeManager,
    out: &mut Vec<TextDrawCommand>,
) {
    let style = metrics.type_style(TypeRole::LabelMedium);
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
    /// Track and handle sizes from the theme.
    geometry: SliderMetrics,
}

impl TrackAxis {
    pub(crate) fn new(
        rect: LayoutRect,
        orientation: SliderOrientation,
        geometry: SliderMetrics,
    ) -> Self {
        Self {
            rect,
            vertical: orientation == SliderOrientation::Vertical,
            mirrored: false,
            geometry,
        }
    }

    /// Track and handle sizes of this axis.
    pub(crate) fn geometry(&self) -> SliderMetrics {
        self.geometry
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
        let inset = self.geometry.travel_inset();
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
        let handle_height = self.geometry.handle_height;
        if self.vertical {
            LayoutRect::new(
                cx + handle_height * 0.5 + 4.0,
                cy - LABEL_HEIGHT * 0.5,
                width,
                LABEL_HEIGHT,
            )
        } else {
            LayoutRect::new(
                cx - width * 0.5,
                cy - handle_height * 0.5 - 4.0 - LABEL_HEIGHT,
                width,
                LABEL_HEIGHT,
            )
        }
    }
}

/// The handle of a slider as the theme's `Slider` slot would hold it, with
/// the state style `mix` written in: the handle's own `color` and pill
/// corners stand for whatever the state leaves alone. `active` rides along as
/// the content color, so [`active_color`] can tell a content color the state
/// names from the one its fill implies.
fn handle_slot(
    theme: &ThemeManager,
    local: &StyleOverride,
    mix: &StateMix,
    (width, height): (f32, f32),
    color: Argb,
    active: Argb,
) -> ResolvedSlot {
    let mut slot = resolve(theme, StyleSlot::Slider, local, height);
    slot.fill = color;
    slot.on_fill = active;
    slot.border = None;
    slot.elevation = Elevation::Level0;
    slot.radii = CornerRadius4::all(width * 0.5);
    slot.radii_pressed = None;
    mix.apply(&mut slot);
    slot
}

/// The handle primitive: a `width` dp pill in `color`, with what the
/// instance sets at rest (fill, border, elevation, corners) and the state
/// style `mix` over it.
pub(crate) fn handle_shape(
    theme: &ThemeManager,
    local: &StyleOverride,
    mix: &StateMix,
    rect: LayoutRect,
    clip: LayoutRect,
    width: f32,
    color: Argb,
) -> GpuPrimitiveInstance {
    let look = OwnLook {
        fill: color,
        border: None,
        elevation: Elevation::Level0,
        radii: [width * 0.5; 4],
        content: color,
    }
    .styled(
        theme,
        StyleSlot::Slider,
        local,
        VariantMode::Resting,
        rect.height,
        mix,
    );
    let (border, border_width) = look.border.unwrap_or((Argb::TRANSPARENT, 0.0));
    let handle = shape(rect, clip, look.radii, look.fill, border, border_width);
    if look.elevation == Elevation::Level0 {
        handle
    } else {
        handle.with_elevation(look.elevation)
    }
}

/// The active-track color under the state style `mix`: the content color the
/// state names. The color a state's fill implies for content over it belongs
/// to the handle, not to the track, and is left out.
fn active_color(
    theme: &ThemeManager,
    local: &StyleOverride,
    mix: &StateMix,
    colors: &SliderColors,
    geometry: SliderMetrics,
) -> Argb {
    if mix.is_empty() {
        return colors.active;
    }
    let content = mix.content(colors.active);
    let slot = handle_slot(
        theme,
        local,
        mix,
        (geometry.handle_width, geometry.handle_height),
        colors.handle,
        colors.active,
    );
    if content == slot.on_fill {
        colors.active
    } else {
        content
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
    /// When the tick marks and stop indicators show.
    pub ticks: SliderTicks,
    /// Colors with the state styles of every part written in.
    pub colors: &'a SliderColors,
    /// Corner where two segments meet (theme `Minimal`).
    pub inside: f32,
    pub theme: &'a ThemeManager,
    /// Per-instance state styles over the theme's `Slider` slot.
    pub style: &'a StyleOverride,
    /// State style of each handle, in the order of `handles`; a handle with
    /// none paints its own look.
    pub mixes: &'a [StateMix],
}

impl TrackPaint<'_> {
    pub(crate) fn paint(&self, out: &mut Vec<GpuPrimitiveInstance>) {
        let axis = self.axis;
        let geometry = axis.geometry();
        let c = self.colors;
        let none = Argb::TRANSPARENT;
        let length = axis.length();
        let track = geometry.track_height;
        let outer = track * 0.5;
        // With no gap the track runs under the handle in one piece.
        let gap = geometry.handle_gap;
        let in_gap = |d: f32| {
            self.handles
                .iter()
                .any(|(h, w)| gap > 0.0 && d > h - w * 0.5 - gap && d < h + w * 0.5 + gap)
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
                    axis.bar(from, to, track),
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
            if gap > 0.0 {
                segment(cursor, h - w * 0.5 - gap, out);
                cursor = h + w * 0.5 + gap;
            } else {
                segment(cursor, *h, out);
                cursor = *h;
            }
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
        match self.ticks {
            SliderTicks::Hidden => {}
            _ if self.steps > 0 => {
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
            }
            ticks => {
                let (a, b) = axis.travel();
                for d in [a, b] {
                    if in_gap(d) {
                        continue;
                    }
                    if !in_active(d) {
                        dot(d, c.stop, out);
                    } else if ticks == SliderTicks::Always {
                        dot(d, c.tick_active, out);
                    }
                }
            }
        }
        for (i, (h, w)) in self.handles.iter().enumerate() {
            out.push(handle_shape(
                self.theme,
                self.style,
                self.mixes.get(i).unwrap_or(&StateMix::NONE),
                axis.bar(h - w * 0.5, h + w * 0.5, geometry.handle_height),
                self.clip,
                *w,
                c.handle,
            ));
        }
    }
}

/// The colors a slider paints in its current state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SliderColors {
    /// Active track.
    pub active: Argb,
    /// Inactive track.
    pub inactive: Argb,
    /// Handle, before the state style of the `Slider` slot.
    pub handle: Argb,
    /// Tick mark over the active track.
    pub tick_active: Argb,
    /// Tick mark over the inactive track.
    pub tick_inactive: Argb,
    /// Stop indicator at an end of a continuous slider.
    pub stop: Argb,
}

impl SliderColors {
    /// The resting colors from the scheme: the active track and the handle
    /// in `primary`, the inactive track in `secondary_container`, each tick in
    /// the color that reads over the track under it and the stop indicator
    /// in the active-track color. Disabled colors when `disabled`.
    pub(crate) fn resting(disabled: bool, theme: &ThemeManager) -> Self {
        let s = theme.scheme();
        let levels = theme.state_layers();
        if disabled {
            let content = disabled_content_with(s.on_surface, &levels);
            Self {
                active: content,
                inactive: disabled_container_with(s.on_surface, &levels),
                handle: content,
                tick_active: s.inverse_on_surface,
                tick_inactive: content,
                stop: content,
            }
        } else {
            Self {
                active: s.primary,
                inactive: s.secondary_container,
                handle: s.primary,
                tick_active: s.on_primary,
                tick_inactive: s.on_secondary_container,
                stop: s.primary,
            }
        }
    }

    /// The colors to paint: the resting colors with the state style `handle`
    /// of the `Slider` slot (its content color is the active track, and the
    /// stop indicator follows it), `track` of the `SliderTrack` slot (its
    /// fill is the inactive track, its content color the ticks over it) and
    /// `tick` of the `SliderTick` slot (its fill is every tick and stop
    /// indicator).
    pub(crate) fn styled(
        disabled: bool,
        theme: &ThemeManager,
        local: &StyleOverride,
        geometry: SliderMetrics,
        handle: &StateMix,
        (track, tick): (&StateMix, &StateMix),
    ) -> Self {
        let mut c = Self::resting(disabled, theme);
        c.active = active_color(theme, local, handle, &c, geometry);
        c.stop = c.active;
        if !track.is_empty() {
            let look = track.over(OwnLook::flat(c.inactive, [0.0; 4], c.tick_inactive));
            c.inactive = look.fill;
            c.tick_inactive = look.content;
        }
        if !tick.is_empty() {
            let paint = |color: Argb| tick.over(OwnLook::flat(color, [0.0; 4], color)).fill;
            c.tick_active = paint(c.tick_active);
            c.tick_inactive = paint(c.tick_inactive);
            c.stop = paint(c.stop);
        }
        c
    }
}

/// Horizontal slider. `on_change` fires once per distinct value produced by
/// pointer, keyboard or assistive input; `set_value` is silent.
///
/// The start and the end of a drag are the press of the handle:
/// `with_on_press_change(true)` when the pointer goes down on the slider
/// (the drag starts and `on_change` follows the pointer) and
/// `with_on_press_change(false)` when it is released or cancelled, after
/// `on_release`.
pub struct Md3Slider {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Widget id of the slider.
    pub id: WidgetId,
    // The name and the disabled state are private and changed through
    // setters that mark, so the paint can be retained.
    name: String,
    disabled: bool,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)).
    autofocus: iron_controls::widget_kit::autofocus::Autofocus,
    /// Accessible description of the slider.
    accessible_description: Option<String>,
    value: f32,
    min: f32,
    max: f32,
    steps: u32,
    dragging: bool,
    /// The lens the handle turns into while it is dragged.
    lens: HeldLens,
    flags: InteractionFlags,
    on_change: Callback<dyn Fn(f32)>,
    /// End of a drag or confirmation by the keyboard.
    on_release: Callback<dyn Fn(f32)>,
    orientation: SliderOrientation,
    formatter: Option<Formatter>,
    /// Numeric format of the label when there is no `formatter`.
    number_format: Option<NumberFormat>,
    /// Reactive sources (None = fixed); `value_bind` is two-way.
    value_bind: Option<Bind<f32>>,
    disabled_bind: Option<Bind<bool>>,
    /// Per-instance state styles over the theme's `Slider` slot.
    style: StyleOverride,
    /// Style of the current interaction state, and the change between states.
    fade: StateFade,
    /// The same for the inactive track and the tick marks.
    parts: PartFades,
    /// Tick marks and value label.
    display: SliderDisplay,
    /// Retained layout (the sheet is a single node; value and state are paint only).
    retained: Retained,
    /// Text direction of the last layout (horizontal mirrored in RTL).
    rtl: bool,
    /// The interaction events reported to the app (hover, focus, press,
    /// long press, double click) and the signals they are published to.
    interaction: InteractionEvents,
    /// The error and the required flag.
    status: iron_controls::widget_kit::field_status::FieldStatus,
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
    #[cfg_attr(feature = "inspector", track_caller)]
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
            autofocus: iron_controls::widget_kit::autofocus::Autofocus::NONE,
            accessible_description: None,
            value: min,
            min,
            max,
            steps: 0,
            dragging: false,
            lens: HeldLens::default(),
            flags: InteractionFlags::default(),
            interaction: InteractionEvents::NONE,
            status: iron_controls::widget_kit::field_status::FieldStatus::new(),
            on_change: Callback::none(),
            on_release: Callback::none(),
            orientation: SliderOrientation::Horizontal,
            formatter: None,
            number_format: None,
            value_bind,
            disabled_bind: None,
            style: StyleOverride::NONE,
            fade: StateFade::default(),
            parts: PartFades::default(),
            display: SliderDisplay::default(),
            retained,
            rtl: false,
        };
        slider.value = slider.snap(value);
        slider
    }

    with_id_builder!();
    iron_controls::style_override_builders!();
    slider_display_builders!();
    // A slider has no line under it and no error colors of its own: the
    // status reaches the `error` style state and assistive technology.
    iron_controls::field_status_builders!(field status, retained retained, no_supporting);
    iron_controls::autofocus!(builders field autofocus);

    /// The interaction state the style follows; `dragged` while the handle
    /// is being dragged.
    fn interaction_state(&self) -> InteractionState {
        self.status.state(
            self.flags
                .interaction(self.disabled, InteractionState::REST.dragged(self.dragging)),
        )
    }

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
        self.on_change.set(Rc::new(callback));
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
        self.on_release.set(Rc::new(callback));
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

    /// Whether the value label shows now (see [`Self::with_value_label`]).
    pub fn shows_value_label(&self) -> bool {
        self.display
            .value_label
            .shows(self.dragging, self.flags.focused && !self.disabled)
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
        changed |= self.status.sync();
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
    /// the track inset by half its height, so the ends keep their round cap,
    /// or by half of a round handle, so it stays inside the box.
    pub fn track_span(&self, rect: LayoutRect) -> (f32, f32) {
        let inset = self.geometry().travel_inset();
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

    /// Track and handle sizes, from the theme of the last layout.
    pub fn geometry(&self) -> SliderMetrics {
        self.metrics.components().slider
    }

    /// The track axis on `rect`, mirrored in RTL.
    fn axis(&self, rect: LayoutRect) -> TrackAxis {
        TrackAxis::new(rect, self.orientation, self.geometry()).mirrored(self.mirrored())
    }

    /// Center (x, y) of the handle on both axes.
    pub fn handle_center(&self, rect: LayoutRect) -> (f32, f32) {
        let axis = self.axis(rect);
        axis.point(axis.dist_of(self.fraction()))
    }

    /// Rectangle of the value label above the handle (beside it when
    /// vertical); it shows as [`Self::with_value_label`] says.
    pub fn value_label_rect(&self, rect: LayoutRect) -> LayoutRect {
        let style = self.metrics.type_style(TypeRole::LabelMedium);
        let width =
            (styled_text_width(&self.formatted_value(), &style) + 24.0).max(LABEL_MIN_WIDTH);
        if self.orientation == SliderOrientation::Vertical {
            let axis = self.axis(rect);
            return axis.label_rect(axis.dist_of(self.fraction()), width);
        }
        let handle_top = rect.y + (rect.height - self.geometry().handle_height) * 0.5;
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
        let changed = (self.value - before).abs() > f32::EPSILON;
        // A key is one step: the new value, or the end it was already at.
        let at_limit =
            (value >= self.max && before >= self.max) || (value <= self.min && before <= self.min);
        iron_controls::widget_kit::feedback::stepped(changed, at_limit);
        if changed {
            self.on_release.call(self.value);
        }
        response
    }

    /// The pointer moved the handle. A discrete slider announces each stop
    /// it crosses; a continuous one changes per pixel and announces nothing.
    fn drag_to(&mut self, value: f32) -> EventResponse {
        let before = self.value;
        let response = self.commit(value);
        if self.steps > 0 && (self.value - before).abs() > f32::EPSILON {
            iron_controls::widget_kit::feedback::selection();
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
            self.on_change.call(next);
        }
        EventResponse::Consumed
    }

    fn value_at_point(&self, rect: LayoutRect, x: f32, y: f32) -> f32 {
        if self.orientation == SliderOrientation::Vertical {
            let t = self.axis(rect).t_at(x, y);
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

impl Md3Slider {
    iron_controls::interaction_event_builders!(field interaction);

    /// The component's own tick, besides the hold of the interaction events.
    fn tick_inner(&mut self, dt: f32) -> bool {
        let changed = self.sync_props();
        let styled = self.fade.is_styled() || self.parts.is_styled();
        let live = if styled {
            self.interaction_state()
        } else {
            InteractionState::default()
        };
        let fading = self.fade.tick(|| live, dt) | self.parts.tick(live, dt);
        if fading {
            self.retained.mark(Dirty::PAINT);
        }
        let lifting = self.lens.tick(dt, self.dragging);
        if lifting {
            self.retained.mark(Dirty::PAINT);
        }
        changed || fading || lifting
    }

    /// The component's own handling of an event, before the interaction
    /// events are reported.
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Drag, focus and press change the paint; an ignored event
        // (a move that is not a drag and changes no hover) marks nothing.
        let response = 'respond: {
            let inside = rect.contains_point(event.client_x, event.client_y);
            if !self.disabled {
                match event.kind {
                    DomEventKind::PointerDown { x, y, .. } if inside => {
                        self.dragging = true;
                        self.flags.pressed = true;
                        break 'respond self.drag_to(self.value_at_point(rect, x, y));
                    }
                    DomEventKind::PointerMove { x, y } if self.dragging => {
                        break 'respond self.drag_to(self.value_at_point(rect, x, y));
                    }
                    DomEventKind::PointerUp { .. } if self.dragging => {
                        self.dragging = false;
                        self.flags.pressed = false;
                        self.on_release.call(self.value);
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
}

impl Widget for Md3Slider {
    fn ignores_position(&self) -> bool {
        true
    }
    iron_controls::autofocus!(widget field autofocus);
    fn id(&self) -> WidgetId {
        self.id
    }

    iron_controls::interactive_leaf!(retained, interaction);
    /// The slider paints again on every painted frame. Its setters
    /// mark, but copying a retained paint of four shapes costs
    /// more than drawing them: measured on 200 sliders, a hover took about
    /// 1.1 µs longer with the paint retained.
    fn retains_paint(&self) -> bool {
        false
    }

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
        // The handle is the last shape.
        self.lens.paint_handle(
            primitives.len().saturating_sub(1),
            usize::from(self.orientation == SliderOrientation::Vertical),
            clip,
            theme,
            (primitives, text),
            out,
        );
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.autofocus.on_layout(self.id, !self.disabled);
        self.sync_props();
        self.metrics = ctx.ui_metrics;
        self.lens
            .sync(ctx.ui_metrics.anatomy().held_handle, &ctx.motion);
        self.rtl = ctx.is_rtl();
        let state = self.interaction_state();
        let restyled = self
            .fade
            .sync(StyleSlot::Slider, &self.style, ctx, || state)
            | self.parts.sync(ctx, || state);
        if restyled {
            self.retained.mark(Dirty::PAINT);
        }
        let height = self
            .geometry()
            .handle_height
            .max(self.metrics.components().touch_target);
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
        let geometry = self.geometry();
        // What the theme or the instance sets for the current state: the
        // fill and border are the handle's, the content color is the active
        // track's; the inactive track and the ticks follow their own slots.
        let mix = self.fade.mix(
            theme,
            StyleSlot::Slider,
            &self.style,
            geometry.handle_height,
            || self.interaction_state(),
        );
        let (track, tick) = self
            .parts
            .mixes(theme, geometry, || self.interaction_state());
        let c = SliderColors::styled(
            self.disabled,
            theme,
            &self.style,
            geometry,
            &mix,
            (&track, &tick),
        );
        let inside = theme
            .tokens()
            .shape
            .radius(md3_design::tokens::CornerRole::Minimal, 0.0);
        let handle_w = geometry.handle_width_for(self.dragging || self.flags.pressed);
        // In RTL the axis starts at the right edge, so the active segment is
        // to the right of the handle.
        let axis = self.axis(rect);
        let d = axis.dist_of(self.fraction());
        TrackPaint {
            axis,
            clip,
            handles: &[(d, handle_w)],
            active: (0.0, d),
            steps: self.steps,
            ticks: self.display.ticks,
            colors: &c,
            inside,
            theme,
            style: &self.style,
            mixes: std::slice::from_ref(&mix),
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
        if self.shows_value_label() {
            paint_value_label(self.value_label_rect(rect), clip, theme, out);
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.shows_value_label() {
            paint_value_label_text(
                &self.metrics,
                self.formatted_value(),
                self.value_label_rect(rect),
                clip,
                theme,
                out,
            );
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.interaction.intercepts(event) {
            return EventResponse::Consumed;
        }
        let response = self.handle_event_inner(event, rect);
        self.interaction.observe(
            event,
            self.flags.snapshot(),
            self.disabled,
            Some(self.retained.flags()),
        );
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
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // The focus ring follows the painted handle (a pill of the handle width),
        // outside it: the handle is filled in the focus color.
        let geometry = self.geometry();
        let w = geometry.handle_width_for(self.dragging || self.flags.pressed);
        let axis = self.axis(rect);
        let d = axis.dist_of(self.fraction());
        iron_engine_core::core::widget::FocusRing::Shape {
            rect: axis.bar(d - w * 0.5, d + w * 0.5, geometry.handle_height),
            radii: [w * 0.5; 4],
        }
        .outside(theme)
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.fade.set_reduced_motion(reduced);
        self.lens.set_reduced_motion(reduced);
        self.parts.set_reduced_motion(reduced);
    }

    fn tick(&mut self, dt: f32) -> bool {
        // The component's own tick applies a bound `disabled` first.
        let active = self.tick_inner(dt);
        let hold = self.interaction.tick(self.disabled);
        active || hold.waiting
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.interaction.set_wake(&wake);
        Bind::wake(self.value_bind.as_ref(), &wake);
        Bind::wake(self.disabled_bind.as_ref(), &wake);
        self.status.set_wake(&wake);
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut range = AccessibleRange::new(self.value as f64, self.min as f64, self.max as f64);
        if self.steps > 0 {
            range = range.with_step(((self.max - self.min) / (self.steps + 1) as f32) as f64);
        }
        Some(
            self.status.annotate(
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
            ),
        )
    }
}
