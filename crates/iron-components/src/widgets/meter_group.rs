//! # Meter group
//!
//! `Md3MeterGroup` stacks several values in a single segmented track. Each
//! segment takes the fraction `value / (max - min)` of the track (values are
//! clamped to the range; if the sum exceeds the range, all of them are scaled down by the
//! same proportion). Segments are separated by 2 dp and have rounded corners.
//! The legend shows a color dot, label (Label Medium) and formatted value
//! (Body Small).
//!
//! **Default colors** (without `with_color`): the primary, tertiary,
//! secondary and error tonal palettes, in that order, with two tones that alternate by index.
//! Since the HCT tone is the color's L*, contrast depends only on the tone: the "near" tone
//! is the one closest to the track (`surface_container_highest`) that still gives at
//! least 3:1 against it, and the "far" tone is the one closest to the first that gives
//! 3:1 against it (and therefore against the track). In the light theme this comes out at
//! around T50/T15; in the dark one, T55/T90. This way neighboring segments and each
//! segment against the track exceed 3:1 (WCAG 1.4.11, non-text
//! components) in any theme. `with_color` uses the scheme role as is.
//!
//! Accessibility tree: the group is a `Group` with a label and each meter is a
//! `Meter` node with value, minimum and maximum. No animation: `tick` never requests a frame.

use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode, AccessibleRange};
use iron_engine_core::core::dirty::Retained;
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::layout::TextLayout;
use md3_design::MeterMetrics;

const ICON_DP: u32 = 16;

/// Color of a segment, by theme role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeterColor {
    /// Primary color.
    Primary,
    /// Secondary color.
    Secondary,
    /// Tertiary color.
    Tertiary,
    /// Error color.
    Error,
}

/// Default order of segments without `color_role`: neighboring segments use
/// different colors (four roles; with more than four meters the order repeats).
const DEFAULT_COLORS: [MeterColor; 4] = [
    MeterColor::Primary,
    MeterColor::Tertiary,
    MeterColor::Secondary,
    MeterColor::Error,
];

/// Minimum contrast the default tones aim for (a little above 3:1).
const TONE_CONTRAST: f64 = 3.1;

fn contrast_y(a: f64, b: f64) -> f64 {
    let (hi, lo) = if a > b { (a, b) } else { (b, a) };
    (hi / 100.0 + 0.05) / (lo / 100.0 + 0.05)
}

/// (near, far) HCT tones for the default segments over a track of color
/// `track`: `near` is the tone closest to the track with ≥ 3:1 against it,
/// `far` the tone closest to `near` with ≥ 3:1 against `near` (further from
/// the track, so also ≥ 3:1 against it). Contrast depends only on tone (L*).
pub fn contrast_tones(track: md3_design::color::Argb) -> (f64, f64) {
    let y_track = track.to_xyz()[1];
    let y = md3_design::color::Argb::y_from_lstar;
    let light_track = y_track > y(50.0);
    // Walk away from the track (down on light tracks, up on dark ones).
    let step = |t: f64| if light_track { t - 1.0 } else { t + 1.0 };
    let start = if light_track { 100.0 } else { 0.0 };
    let find = |from: f64, against: f64| {
        let mut t = from;
        while (0.0..=100.0).contains(&t) {
            if contrast_y(y(t), against) >= TONE_CONTRAST {
                return t;
            }
            t = step(t);
        }
        if light_track {
            0.0
        } else {
            100.0
        }
    };
    let near = find(start, y_track);
    let far = find(near, y(near));
    (near, far)
}

/// A meter of the group.
#[derive(Debug, Clone, PartialEq)]
pub struct Meter {
    /// Label of the meter.
    pub label: String,
    /// Value of the meter.
    pub value: f64,
    /// Color role, if set.
    pub color_role: Option<MeterColor>,
    /// Path of the (vector) icon shown before the label in the legend.
    pub icon: Option<&'static str>,
}

impl Meter {
    /// Creates a meter with a label and value.
    pub fn new(label: impl Into<String>, value: f64) -> Self {
        Self {
            label: label.into(),
            value,
            color_role: None,
            icon: None,
        }
    }

    /// Sets the color role of the meter.
    pub fn with_color(mut self, role: MeterColor) -> Self {
        self.color_role = Some(role);
        self
    }

    /// Sets the icon by its SVG path.
    pub fn with_icon(mut self, path: &'static str) -> Self {
        self.icon = Some(path);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Orientation of the meter group.
pub enum MeterOrientation {
    #[default]
    /// Horizontal layout.
    Horizontal,
    /// Vertical layout.
    Vertical,
}

/// Legend position: `Start` before the track (above or to the left), `End`
/// after it (below or to the right) and `None` without a legend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Legend position relative to the track.
pub enum MeterLabelPosition {
    /// Legend before the track (above or to the left).
    Start,
    #[default]
    /// Legend after the track (below or to the right).
    End,
    /// No legend.
    None,
}

/// Geometry computed from the widget rectangle.
#[derive(Debug, Clone, PartialEq)]
pub struct MeterGeometry {
    /// Rectangle of the track.
    pub track: LayoutRect,
    /// Rectangle of each segment (one per meter, in order); zero width if
    /// the value is zero.
    pub segments: Vec<LayoutRect>,
    /// Legend row of each meter (empty without a legend).
    pub legend: Vec<LayoutRect>,
}

/// Segmented meter group.
pub struct Md3MeterGroup {
    /// Widget identifier.
    pub id: WidgetId,
    /// Accessible name of the group.
    pub name: String,
    /// Label given by the user (`with_label`); `None` uses the locale default.
    name_user: Option<String>,
    /// The label's source when it is a signal or a computed value.
    name_bind: Option<iron_engine_core::core::prop::Bind<String>>,
    /// Text table of the last layout (pt-BR before the first).
    strings: &'static UiStrings,
    meters: Vec<Meter>,
    meter_ids: Vec<WidgetId>,
    min: f64,
    max: f64,
    orientation: MeterOrientation,
    label_position: MeterLabelPosition,
    number_format: NumberFormat,
    metrics: UiMetrics,
    /// Retained layout marks and annotation (leaf; no public mutators).
    retained: Retained,
}

impl std::fmt::Debug for Md3MeterGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3MeterGroup")
            .field("id", &self.id)
            .field("meters", &self.meters.len())
            .field("min", &self.min)
            .field("max", &self.max)
            .field("orientation", &self.orientation)
            .finish_non_exhaustive()
    }
}

impl Md3MeterGroup {
    /// Creates the group from the given meters.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(meters: Vec<Meter>) -> Self {
        let n = meters.len();
        let strings = UiStrings::of(Locale::default());
        Self {
            id: WidgetId::next(),
            name: strings.meter_group_label.to_owned(),
            name_user: None,
            name_bind: None,
            strings,
            meters,
            meter_ids: (0..n).map(|_| WidgetId::next()).collect(),
            min: 0.0,
            max: 100.0,
            orientation: MeterOrientation::default(),
            label_position: MeterLabelPosition::default(),
            number_format: NumberFormat::for_locale(Locale::default()),
            metrics: UiMetrics::default(),
            retained: Retained::new(),
        }
    }

    with_id_builder!();

    /// Group label for screen readers: a fixed text or a signal the group
    /// follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(
        mut self,
        name: impl Into<iron_engine_core::core::prop::Prop<String>>,
    ) -> Self {
        let (name, bind) = name.into().into_parts();
        self.name = name.clone();
        self.name_user = Some(name);
        self.name_bind = bind.map(|b| {
            b.marking(
                self.retained.handle(),
                iron_engine_core::core::dirty::Dirty::LAYOUT
                    | iron_engine_core::core::dirty::Dirty::PAINT,
            )
        });
        self
    }

    /// Meter range (default 0..100). Values outside it are clamped.
    pub fn with_range(mut self, min: f64, max: f64) -> Self {
        self.min = min;
        self.max = max;
        self
    }

    /// Sets the group orientation.
    pub fn with_orientation(mut self, orientation: MeterOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Sets the legend position.
    pub fn with_label_position(mut self, position: MeterLabelPosition) -> Self {
        self.label_position = position;
        self
    }

    /// Sets the number format.
    pub fn with_number_format(mut self, format: NumberFormat) -> Self {
        self.number_format = format;
        self
    }

    /// Meters of the group.
    pub fn meters(&self) -> &[Meter] {
        &self.meters
    }

    /// Value clamped to the range.
    pub fn clamped(&self, value: f64) -> f64 {
        let (lo, hi) = self.bounds();
        if value.is_nan() {
            lo
        } else {
            value.clamp(lo, hi)
        }
    }

    fn bounds(&self) -> (f64, f64) {
        if self.max > self.min {
            (self.min, self.max)
        } else {
            (self.min, self.min)
        }
    }

    /// Value text (already clamped) with the numeric format.
    pub fn value_text(&self, value: f64) -> String {
        self.number_format.format(self.clamped(value))
    }

    /// Color of segment `index` (and of its legend dot).
    pub fn segment_color(&self, theme: &ThemeManager, index: usize) -> md3_design::color::Argb {
        if let Some(role) = self.meters.get(index).and_then(|m| m.color_role) {
            let s = theme.scheme();
            return match role {
                MeterColor::Primary => s.primary,
                MeterColor::Secondary => s.secondary,
                MeterColor::Tertiary => s.tertiary,
                MeterColor::Error => s.error,
            };
        }
        let s = theme.scheme();
        let (near, far) = contrast_tones(s.surface_container_highest);
        let role = DEFAULT_COLORS
            .get(index % DEFAULT_COLORS.len())
            .unwrap_or(&MeterColor::Primary);
        let palette = match role {
            MeterColor::Primary => &s.primary_palette,
            MeterColor::Secondary => &s.secondary_palette,
            MeterColor::Tertiary => &s.tertiary_palette,
            MeterColor::Error => &s.error_palette,
        };
        palette.tone(if index.is_multiple_of(2) { near } else { far })
    }

    /// Theme sizes of the meter, as of the last layout.
    fn theme(&self) -> MeterMetrics {
        self.metrics.components().meter
    }

    fn has_legend(&self) -> bool {
        self.label_position != MeterLabelPosition::None && !self.meters.is_empty()
    }

    /// Fractions (0..=1) of each meter over the track.
    fn fractions(&self) -> Vec<f64> {
        let (lo, hi) = self.bounds();
        let span = hi - lo;
        let offsets: Vec<f64> = self
            .meters
            .iter()
            .map(|m| self.clamped(m.value) - lo)
            .collect();
        let total: f64 = offsets.iter().sum();
        let denom = span.max(total);
        if denom <= 0.0 {
            return vec![0.0; offsets.len()];
        }
        offsets.iter().map(|o| o / denom).collect()
    }

    /// Geometry of the track, segments and legend inside `rect`.
    pub fn geometry(&self, rect: LayoutRect) -> MeterGeometry {
        let rows = self.meters.len();
        let legend_on = self.has_legend();
        let fractions = self.fractions();
        let (track, legend) = match self.orientation {
            MeterOrientation::Horizontal => {
                let legend_h = if legend_on {
                    self.theme().legend_gap + rows as f32 * self.theme().row
                } else {
                    0.0
                };
                let (track_y, legend_y) = match self.label_position {
                    MeterLabelPosition::Start => (rect.y + legend_h, rect.y),
                    _ => (
                        rect.y,
                        rect.y + self.theme().track + self.theme().legend_gap,
                    ),
                };
                let track = LayoutRect::new(rect.x, track_y, rect.width, self.theme().track);
                let legend = (0..rows)
                    .map(|i| {
                        LayoutRect::new(
                            rect.x,
                            legend_y + i as f32 * self.theme().row,
                            rect.width,
                            self.theme().row,
                        )
                    })
                    .collect::<Vec<_>>();
                (track, legend)
            }
            MeterOrientation::Vertical => {
                let track_x = match self.label_position {
                    MeterLabelPosition::Start => {
                        rect.x + self.theme().legend_column + self.theme().legend_gap
                    }
                    _ => rect.x,
                };
                let track = LayoutRect::new(
                    track_x,
                    rect.y,
                    self.theme().track,
                    self.theme().vertical_length,
                );
                let legend_x = match self.label_position {
                    MeterLabelPosition::Start => rect.x,
                    _ => track_x + self.theme().track + self.theme().legend_gap,
                };
                let legend = (0..rows)
                    .map(|i| {
                        LayoutRect::new(
                            legend_x,
                            rect.y + i as f32 * self.theme().row,
                            self.theme().legend_column,
                            self.theme().row,
                        )
                    })
                    .collect::<Vec<_>>();
                (track, legend)
            }
        };
        let legend = if legend_on { legend } else { Vec::new() };

        let horizontal = self.orientation == MeterOrientation::Horizontal;
        let length = if horizontal {
            track.width
        } else {
            track.height
        } as f64;
        let n = fractions.len();
        let mut start = 0.0_f64;
        let segments = fractions
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let full = f * length;
                let lead = if i > 0 {
                    (self.theme().segment_gap / 2.0) as f64
                } else {
                    0.0
                };
                let tail = if i + 1 < n {
                    (self.theme().segment_gap / 2.0) as f64
                } else {
                    0.0
                };
                let shown = if full > 0.0 {
                    (full - lead - tail).max(0.0)
                } else {
                    0.0
                };
                let s = (start + lead) as f32;
                start += full;
                if horizontal {
                    LayoutRect::new(track.x + s, track.y, shown as f32, track.height)
                } else {
                    LayoutRect::new(track.x, track.y + s, track.width, shown as f32)
                }
            })
            .collect();
        MeterGeometry {
            track,
            segments,
            legend,
        }
    }

    fn flex_style(&self) -> FlexDivStyle {
        let rows = self.meters.len() as f32;
        let mut style = FlexDivStyle::col();
        match self.orientation {
            MeterOrientation::Horizontal => {
                let legend_h = if self.has_legend() {
                    self.theme().legend_gap + rows * self.theme().row
                } else {
                    0.0
                };
                style.height = CssValue::Dp(self.theme().track + legend_h);
            }
            MeterOrientation::Vertical => {
                style.height =
                    CssValue::Dp(self.theme().vertical_length.max(rows * self.theme().row));
                style.width = CssValue::Dp(if self.has_legend() {
                    self.theme().track + self.theme().legend_gap + self.theme().legend_column
                } else {
                    self.theme().track
                });
            }
        }
        style.flex_shrink = 0.0;
        style
    }
}

impl Widget for Md3MeterGroup {
    fn ignores_position(&self) -> bool {
        true
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    iron_engine_core::retained_leaf!(retained);

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        // The default label follows the locale; the user's label wins. Rewritten only if changed.
        self.strings = ctx.strings();
        let want = self
            .name_user
            .as_deref()
            .unwrap_or(self.strings.meter_group_label);
        if self.name != want {
            self.name = want.to_owned();
        }
        let style = self.flex_style();
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        iron_engine_core::core::prop::Bind::wake(self.name_bind.as_ref(), &wake);
    }

    fn tick(&mut self, _dt: f32) -> bool {
        if let Some(name) = self
            .name_bind
            .as_ref()
            .and_then(iron_engine_core::core::prop::Bind::take)
        {
            self.name = name.clone();
            self.name_user = Some(name);
        }
        false
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let geo = self.geometry(rect);
        let clip_arr = clip.to_array();
        let push = |instances: &mut Vec<GpuPrimitiveInstance>,
                    r: LayoutRect,
                    color: [f32; 4],
                    radius: f32| {
            instances.push(GpuPrimitiveInstance {
                bounds: r.to_array(),
                clip_bounds: clip_arr,
                corner_radii: [radius; 4],
                bg_color: color,
                state_color: [0.0; 4],
                border_color: [0.0; 4],
                ripple_data: [0.0; 4],
                shadow_data: [0.0; 4],
                shadow_key: [0.0; 4],
                notch_data: [0.0; 4],
            });
        };
        let radius = self.theme().track / 2.0;
        push(
            instances,
            geo.track,
            s.surface_container_highest.to_linear_f32_rgba(),
            radius,
        );
        for (i, seg) in geo.segments.iter().enumerate() {
            if seg.width <= 0.0 || seg.height <= 0.0 {
                continue;
            }
            let color = self.segment_color(theme, i).to_linear_f32_rgba();
            push(instances, *seg, color, radius);
        }
        for (i, row) in geo.legend.iter().enumerate() {
            let dot = LayoutRect::new(
                row.x,
                row.y + (self.theme().row - self.theme().dot) / 2.0,
                self.theme().dot,
                self.theme().dot,
            );
            let color = self.segment_color(theme, i).to_linear_f32_rgba();
            push(instances, dot, color, self.theme().dot / 2.0);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.has_legend() {
            return;
        }
        let s = theme.scheme();
        let geo = self.geometry(rect);
        let label = self.metrics.type_style(TypeRole::LabelMedium);
        let value = self.metrics.type_style(TypeRole::BodySmall);
        let clip_arr = clip.to_array();
        for (i, row) in geo.legend.iter().enumerate() {
            let Some(m) = self.meters.get(i) else {
                continue;
            };
            let mut x = row.x + self.theme().dot + self.theme().dot_text_gap;
            if let Some(path) = m.icon {
                out.push(TextDrawCommand::icon(
                    path,
                    row.x + self.theme().dot + 4.0,
                    row.y + (self.theme().row - ICON_DP as f32) / 2.0,
                    ICON_DP,
                    s.on_surface_variant.to_linear_f32_rgba(),
                    clip_arr,
                ));
                x += ICON_DP as f32 + 8.0;
            }
            let baseline = row.y + self.theme().row / 2.0 + baseline_offset(label.size);
            out.push(TextDrawCommand::styled(
                m.label.clone(),
                x,
                baseline,
                &label,
                s.on_surface.to_linear_f32_rgba(),
                clip_arr,
            ));
            let text = self.value_text(m.value);
            let w = TextLayout::shape_styled(&text, &value).width;
            let vb = row.y + self.theme().row / 2.0 + baseline_offset(value.size);
            out.push(TextDrawCommand::styled(
                text,
                row.x + row.width - w,
                vb,
                &value,
                s.on_surface_variant.to_linear_f32_rgba(),
                clip_arr,
            ));
        }
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                .with_label(self.name.clone()),
        )
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let geo = self.geometry(rect);
        let (lo, hi) = self.bounds();
        self.meters
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                let id = self.meter_ids.get(i).copied()?;
                let segment = geo.segments.get(i).copied()?;
                let v = self.clamped(m.value);
                Some(
                    AccessibleNode::new(id, AccessibilityRole::Meter, segment)
                        .with_label(m.label.clone())
                        .with_value(self.value_text(m.value))
                        .with_range(AccessibleRange::new(v, lo, hi)),
                )
            })
            .collect()
    }
}
