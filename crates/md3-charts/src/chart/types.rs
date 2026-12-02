//! Public and internal chart types.

use super::*;

/// Chart kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChartKind {
    /// Linhas.
    Line,
    /// Area.
    Area,
    /// Barras.
    Bar,
    /// Scatter.
    Scatter,
    /// Pizza.
    Pie,
    /// Rosca.
    Donut,
}

impl ChartKind {
    /// The kind's name in `strings` (it was pt-BR only).
    pub(super) fn name_in(self, strings: &UiStrings) -> &'static str {
        match self {
            Self::Line => strings.chart_line,
            Self::Area => strings.chart_area,
            Self::Bar => strings.chart_bar,
            Self::Scatter => strings.chart_scatter,
            Self::Pie => strings.chart_pie,
            Self::Donut => strings.chart_donut,
        }
    }

    pub(super) fn is_radial(self) -> bool {
        matches!(self, Self::Pie | Self::Donut)
    }

    /// Kinds with zoom and pan.
    pub fn zoomable(self) -> bool {
        matches!(self, Self::Line | Self::Area | Self::Scatter)
    }
}

/// x axis scale.
#[derive(Debug, Clone, PartialEq)]
pub enum XAxis {
    /// Numbers.
    Linear,
    /// Seconds since 1970-01-01 (UTC).
    Time,
    /// Categories; the x of each point is the category index.
    Category(Vec<String>),
}

/// A data series `(x, y)`. Line and area expect ascending x.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    /// Series name (legend and table).
    pub name: String,
    /// Pontos `(x, y)`.
    pub points: Vec<(f64, f64)>,
}

impl Series {
    /// Series with a name and points `(x, y)`.
    pub fn new(name: impl Into<String>, points: Vec<(f64, f64)>) -> Self {
        Self {
            name: name.into(),
            points,
        }
    }

    /// Values with x = index (0, 1, 2…).
    pub fn from_values(name: impl Into<String>, values: &[f64]) -> Self {
        Self::new(
            name,
            values
                .iter()
                .enumerate()
                .map(|(i, v)| (i as f64, *v))
                .collect(),
        )
    }
}

/// Visible window in data.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// Lower bound of x, in data.
    pub x0: f64,
    /// Upper bound of x, in data.
    pub x1: f64,
    /// Lower bound of y, in data.
    pub y0: f64,
    /// Upper bound of y, in data.
    pub y1: f64,
}

impl View {
    pub(super) fn hash_into(&self, h: &mut DefaultHasher) {
        for v in [self.x0, self.x1, self.y0, self.y1] {
            v.to_bits().hash(h);
        }
    }
}

/// Geometry of a frame.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartGeometry {
    /// Title area, if any.
    pub title: Option<LayoutRect>,
    /// Plot area (the canvas texture).
    pub plot: LayoutRect,
    /// Legend items: rectangle and index (series or slice).
    pub legend: Vec<(LayoutRect, usize)>,
    /// The last legend entry, "+N", for the `N` items that did not
    /// fit in its lines.
    pub legend_more: Option<(LayoutRect, usize)>,
    /// Ticks of the y axis: value, y in dp and label.
    pub y_ticks: Vec<(f64, f32, String)>,
    /// Ticks of the x axis: x in dp and label.
    pub x_ticks: Vec<(f32, String)>,
    /// Visible window.
    pub view: View,
}

/// Measurement of the last rasterization.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RasterInfo {
    /// CPU time of the rasterization (µs).
    pub micros: u64,
    /// Points considered (before the per-column reduction).
    pub points: usize,
    /// Stroke segments drawn.
    pub segments: usize,
    /// Canvas size in pixels.
    pub size_px: (u32, u32),
}

#[derive(Debug, Default)]
pub(super) struct Raster {
    pub(super) key: u64,
    pub(super) texture: SurfaceSlot,
    /// Only the series (no grid), used during the entry.
    pub(super) anim_key: u64,
    pub(super) anim_texture: SurfaceSlot,
    /// Backend chosen for this chart (`None` = the host's).
    pub(super) backend: Option<CanvasBackend>,
    pub(super) info: Option<RasterInfo>,
    pub(super) count: u64,
}

impl Raster {
    /// A background rasterization ended since the last call (told once).
    pub(super) fn notice_finished(&mut self) -> bool {
        // Both are asked: `|` and not `||`.
        self.texture.notice_finished() | self.anim_texture.notice_finished()
    }

    /// A rasterization is running on the compute executor.
    pub(super) fn is_rasterizing(&self) -> bool {
        self.texture.pending_key().is_some() || self.anim_texture.pending_key().is_some()
    }
}

/// Rasterized layer of the plot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Layer {
    /// Grid and series at the given progress (`f32` bits); 1.0 = rest.
    Full(u32),
    /// Only the series in the final state; the entry transforms it on the GPU.
    Series,
}

/// Visual of the entry animation. The default is [`EntryStyle::Draw`]
/// (current visual). The others are opt-in and cheap: they use at most 4
/// rasterizations in a whole entry, transforming the final raster on the GPU.
/// A style that does not apply to the chart kind falls back to `Draw`; bars
/// always keep their own entry (they grow from the baseline).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EntryStyle {
    /// Current: lines grow from the base, points grow, slices open their angle
    /// (re-rasterizes on every frame of the entry, except bars).
    #[default]
    Draw,
    /// Line and area: reveals from left to right (clipping of the final
    /// raster) with opacity `min(1, p / 0.3)`.
    Wipe,
    /// Line, area, scatter, pie and donut: opacity only.
    Fade,
    /// Scatter: points as circles of radius `3.5 · p` (up to 2,000 points,
    /// above that `Fade`). Pie and donut: scale at the center with opacity.
    Grow,
    /// Pie and donut: the final raster rotates at the center with opacity.
    Spin,
}

/// Stacking of bars and areas (default [`Stacking::None`]).
/// Series are stacked by point index; positives rise from 0
/// and negatives go down (diverging stacking).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Stacking {
    /// Side by side (grouped bars) or overlapping (areas).
    #[default]
    None,
    /// Summed values.
    Stacked,
    /// Each index sums to 100 % (by the sum of absolute values).
    Percent,
}

/// Orientation of the bars (default [`Orientation::Vertical`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Orientation {
    /// Categories on the horizontal axis, values on the vertical.
    #[default]
    Vertical,
    /// Categories on the vertical axis (top to bottom), values on the
    /// horizontal.
    Horizontal,
}

/// Interpolation of lines and areas (default [`Curve::Linear`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Curve {
    /// Straight segments between the points.
    #[default]
    Linear,
    /// Steps: the value holds until the next point (step-after).
    Step,
    /// Monotone cubic (Fritsch–Carlson): smooth and never overshooting the data.
    Smooth,
}
