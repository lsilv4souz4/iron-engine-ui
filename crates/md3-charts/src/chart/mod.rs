//! # `Md3Chart`
//!
//! A chart widget for all kinds ([`ChartKind`]): line, area,
//! grouped bars, scatter, pie and donut.
//!
//! * **Drawing**: the plot area (grid, series, slices) is rasterized on the
//!   2D canvas ([`Canvas2D`]) and goes to the screen as an external
//!   texture; axes, legend, active marker and tooltip are primitives and
//!   text on top. The rasterization is redone only when data, size, theme
//!   or zoom change (cache key); the bars' entry does not rasterize
//!   per frame (they grow by a transform on the GPU); hovering the mouse
//!   does not rasterize. Series with more points than 4 × the width in pixels are
//!   reduced to a minimum and maximum per pixel column (the drawing is the same).
//! * **Scales** ([`XAxis`]): linear and time (UTC seconds) with "nice"
//!   ticks, or category (bars, pie and donut).
//! * **Colors**: series `i` in HCT with the theme's primary hue rotated by the
//!   golden angle (137.5° per series), chroma ≥ 48 and tone 40 in light and 80 in
//!   dark, so the colors change with the theme seed.
//! * **Spring entry** (`md3_design::motion`, `SlowSpatial`): lines and bars
//!   grow from the baseline, slices open their angle and points grow; with reduced
//!   motion the chart appears ready. `tick` only asks for frames
//!   during the entry (zero work at rest).
//! * **Accessibility**: the chart node (`Group`, focusable) has the title as
//!   label and a summary as description (kind, series, minimums, maximums,
//!   last value or percentages). The hidden data table (`Table`, with
//!   `ColumnHeader`, `Row` and `Cell` positioned at the points) is navigable:
//!   Left/Right walk through the points, Up/Down switch series,
//!   Home/End go to the ends, PageUp/PageDown jump 10; the current cell is the
//!   active descendant and the same text appears in the tooltip.
//! * **Zoom and pan** (line, area, scatter): Ctrl + wheel or pinch at the cursor
//!   point, dragging pans, double click resets; on the keyboard `+`/`-` zoom
//!   around the active point, Shift + Left/Right (and Up/Down in
//!   scatter) pan and `0` returns to the full view.
//! * **Export**: [`Md3Chart::export_csv`] always; `Md3Chart::export_png`
//!   with the `image-png` feature (own encoder from `iron-engine-core`; only the plot
//!   area, without the axis texts).

use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

use iron_engine_core::layout::NodeId;

use crate::surface::{
    legend_layout, LayerSpec, LegendLayout, LegendSlot, PlotSurface, SurfaceSlot, WakeCell,
};
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind, GesturePhase};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::canvas::{Canvas2D, CanvasColor, Path2D};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::paint::PaintCommand;
use iron_engine_core::scene::CanvasBackend;
use iron_engine_core::text::layout::TextLayout;
use md3_design::color::{Argb, Hct};
use md3_design::motion::spring::{SpringPreset, SpringSolver};

use crate::scale::{
    format_datetime_in, format_time_in, nice_ticks, tick_decimals, time_ticks, LinearScale,
};

/// Pixels per dp of the rasterization (sharp on 1× and 2× screens).
pub const RASTER_SCALE: f32 = 2.0;
/// Pixel limit of the canvas; above it the scale drops.
/// Default height (dp).
pub const DEFAULT_HEIGHT: f32 = 280.0;
/// Above this, the `Grow` scatter falls back to `Fade` (cost of the circles).
const SCATTER_GROW_MAX_POINTS: usize = 2000;
/// Rows of the hidden table exposed around the active point.
const TABLE_WINDOW: usize = 21;
const ZOOM_STEP: f64 = 1.25;
const PAN_STEP: f64 = 0.1;
/// Maximum distance (dp) for the pointer to activate a scatter point.
const SCATTER_HIT_DP: f32 = 24.0;

mod curve;
mod data;
#[cfg(test)]
mod entry_style_tests;
mod geometry;
mod interaction;
#[cfg(test)]
mod offload_tests;
mod point_grid;
#[cfg(test)]
mod r75_tests;
mod render;
mod types;
mod widget;
#[cfg(test)]
mod window_tests;

pub(crate) use curve::{apply_curve, decimate};
use curve::{nearest_x, visible_range, x_sorted};
pub use types::{
    ChartGeometry, ChartKind, Curve, EntryStyle, Orientation, RasterInfo, Series, Stacking, View,
    XAxis,
};
use types::{Layer, Raster};

/// `(base, top)` per series and index.
type Stacks = Arc<Vec<Vec<(f64, f64)>>>;

/// What the plot is drawn from: the data and the options that change
/// its shape. Owned behind an [`Arc`] so that the rasterization, a job of the
/// conductor's compute executor, reads the same data as the widget without a
/// copy; a change while a job runs copies it once (`Arc::make_mut`).
#[derive(Debug)]
pub struct ChartData {
    kind: ChartKind,
    x_axis: XAxis,
    series: Vec<Series>,
    revision: u64,
    /// Variations (all off by default).
    stacking: Stacking,
    orientation: Orientation,
    curve: Curve,
    /// Size of each point per series (bubbles); empty = plain scatter.
    bubble_sizes: Vec<Vec<f64>>,
    /// Combined: the series from this index on are lines.
    line_from: Option<usize>,
    /// Combined: the lines use the secondary y axis (on the right).
    secondary: bool,
    /// Everything derived from the data, once per revision.
    derived: Mutex<Arc<data::Derived>>,
    /// Laid out right to left (the drawing reads it, so it is
    /// data: a change is a new revision).
    rtl: bool,
    /// The texts of the layout's locale (the summary reads them).
    strings: &'static UiStrings,
}

impl Clone for ChartData {
    fn clone(&self) -> Self {
        Self {
            kind: self.kind,
            x_axis: self.x_axis.clone(),
            series: self.series.clone(),
            revision: self.revision,
            stacking: self.stacking,
            orientation: self.orientation,
            curve: self.curve,
            bubble_sizes: self.bubble_sizes.clone(),
            line_from: self.line_from,
            secondary: self.secondary,
            // Per revision: the copy computes its own on demand.
            derived: Mutex::default(),
            rtl: self.rtl,
            strings: self.strings,
        }
    }
}

impl std::ops::Deref for Md3Chart {
    type Target = ChartData;
    fn deref(&self) -> &ChartData {
        &self.data
    }
}

/// Subdivisions per segment of the smooth curve.
const SMOOTH_STEPS: usize = 8;

#[derive(Debug, Clone, Copy)]
struct Drag {
    x: f32,
    y: f32,
    view: View,
    moved: bool,
}

/// Material 3 chart (see the module).
#[derive(Debug)]
pub struct Md3Chart {
    id: WidgetId,
    table_id: WidgetId,
    /// The legend list and one id per legend item (grown on use).
    legend_id: WidgetId,
    legend_ids: RefCell<Vec<WidgetId>>,
    /// What the app set itself; the rest follows the locale of the
    /// layout (the title, the number format and the pie's series name were
    /// pt-BR whatever the locale).
    own_title: bool,
    own_number_format: bool,
    /// The layout's locale (the CSV's export table).
    locale: Locale,
    /// The pie's series has the default name (the locale's "Value").
    value_name: bool,
    /// Where the chart writes its active point (see
    /// [`Md3Chart::with_active_signal`]).
    active_signal: Option<iron_engine_core::core::graph::Signal<Option<(usize, usize)>>>,
    /// What the app writes to that signal; the widget follows it.
    active_bind: Option<iron_engine_core::core::prop::Bind<Option<(usize, usize)>>>,
    header_ids: Vec<WidgetId>,
    /// `TABLE_WINDOW` rows × (columns + 1): the last one is the `Row` node.
    cell_ids: Vec<WidgetId>,
    /// Data and shape options (see [`ChartData`]); read through `Deref`.
    data: Arc<ChartData>,
    /// Host wakeup; with it the CPU rasterization is a conductor job.
    wake: WakeCell,
    /// The theme handed to the rasterization job (one copy per theme).
    job_theme: crate::surface::JobTheme,
    title: String,
    x_label: String,
    y_label: String,
    width: Option<f32>,
    height: f32,
    legend: bool,
    number_format: NumberFormat,
    metrics: UiMetrics,
    entry: SpringSolver,
    entry_style: EntryStyle,
    reduced_motion: bool,
    active: Option<(usize, usize)>,
    focused: bool,
    view: Option<View>,
    drag: Option<Drag>,
    pointer: (f32, f32),
    raster: RefCell<Raster>,
    last_rect: Cell<LayoutRect>,
    /// (primitives, texts) of the tooltip at the end of the last paint.
    tip_counts: Cell<(usize, usize)>,
    /// Geometry of the last `rect` (key, geometry).
    geo_cache: RefCell<Option<(u64, Rc<ChartGeometry>)>>,
    /// Diagnostics: how many times the geometry was computed.
    geometry_count: Cell<u64>,
    /// Marks and annotation of the retained layout (sheet). Data, zoom, focus and
    /// the animated entry mark `Dirty::PAINT`.
    retained: Retained,
}

impl Md3Chart {
    /// Creates a chart of kind `kind` with the given series.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(kind: ChartKind, series: Vec<Series>) -> Self {
        let mut entry = SpringSolver::new(0.0, SpringPreset::SlowSpatial);
        entry.set_target(1.0);
        let mut chart = Self {
            id: WidgetId::next(),
            table_id: WidgetId::next(),
            legend_id: WidgetId::next(),
            legend_ids: RefCell::new(Vec::new()),
            active_signal: None,
            active_bind: None,
            header_ids: Vec::new(),
            cell_ids: Vec::new(),
            data: Arc::new(ChartData {
                kind,
                x_axis: if kind.is_radial() || kind == ChartKind::Bar {
                    XAxis::Category(Vec::new())
                } else {
                    XAxis::Linear
                },
                series,
                revision: 0,
                stacking: Stacking::None,
                orientation: Orientation::Vertical,
                curve: Curve::Linear,
                bubble_sizes: Vec::new(),
                line_from: None,
                secondary: false,
                derived: Mutex::default(),
                rtl: false,
                strings: UiStrings::of(Locale::default()),
            }),
            wake: WakeCell::default(),
            job_theme: crate::surface::JobTheme::default(),
            title: kind.name_in(UiStrings::of(Locale::default())).to_owned(),
            own_title: false,
            own_number_format: false,
            locale: Locale::default(),
            value_name: false,
            x_label: "x".into(),
            y_label: "y".into(),
            width: None,
            height: DEFAULT_HEIGHT,
            legend: true,
            number_format: NumberFormat::for_locale(Locale::default()),
            metrics: UiMetrics::default(),
            entry,
            entry_style: EntryStyle::Draw,
            reduced_motion: false,
            active: None,
            focused: false,
            view: None,
            drag: None,
            pointer: (0.0, 0.0),
            raster: RefCell::new(Raster::default()),
            last_rect: Cell::new(LayoutRect::default()),
            tip_counts: Cell::new((0, 0)),
            geo_cache: RefCell::new(None),
            retained: Retained::new(),
            geometry_count: Cell::new(0),
        };
        chart.alloc_ids();
        chart
    }

    /// The data for writing. Copies it once if a rasterization job
    /// still reads it.
    fn data_mut(&mut self) -> &mut ChartData {
        Arc::make_mut(&mut self.data)
    }

    /// Line chart with the given series.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn line(series: Vec<Series>) -> Self {
        Self::new(ChartKind::Line, series)
    }

    /// Area chart with the given series.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn area(series: Vec<Series>) -> Self {
        Self::new(ChartKind::Area, series)
    }

    /// Grouped bars: one bar per series in each category.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn bar(categories: Vec<String>, series: Vec<Series>) -> Self {
        Self::new(ChartKind::Bar, series).with_x_axis(XAxis::Category(categories))
    }

    /// Scatter with the given series.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn scatter(series: Vec<Series>) -> Self {
        Self::new(ChartKind::Scatter, series)
    }

    /// Pie: one slice per label.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn pie(labels: Vec<String>, values: &[f64]) -> Self {
        let mut c = Self::new(
            ChartKind::Pie,
            vec![Series::from_values(
                UiStrings::of(Locale::default()).chart_value,
                values,
            )],
        )
        .with_x_axis(XAxis::Category(labels));
        c.value_name = true;
        c
    }

    /// Donut: a pie with a hole of 60 % of the radius.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn donut(labels: Vec<String>, values: &[f64]) -> Self {
        let mut c = Self::new(
            ChartKind::Donut,
            vec![Series::from_values(
                UiStrings::of(Locale::default()).chart_value,
                values,
            )],
        )
        .with_x_axis(XAxis::Category(labels));
        c.value_name = true;
        c
    }

    /// Barras empilhadas.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn stacked_bar(categories: Vec<String>, series: Vec<Series>) -> Self {
        Self::bar(categories, series).with_stacking(Stacking::Stacked)
    }

    /// Bars stacked to 100 %.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn percent_bar(categories: Vec<String>, series: Vec<Series>) -> Self {
        Self::bar(categories, series).with_stacking(Stacking::Percent)
    }

    /// Horizontal bars (combines with [`Md3Chart::with_stacking`]).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn horizontal_bar(categories: Vec<String>, series: Vec<Series>) -> Self {
        Self::bar(categories, series).with_orientation(Orientation::Horizontal)
    }

    /// Stacked area (the series are summed by point index).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn stacked_area(series: Vec<Series>) -> Self {
        Self::area(series).with_stacking(Stacking::Stacked)
    }

    /// Bubbles: scatter with one size per point (`sizes[series][i]`,
    /// bubble area proportional to the value).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn bubble(series: Vec<Series>, sizes: Vec<Vec<f64>>) -> Self {
        Self::scatter(series).with_bubble_sizes(sizes)
    }

    /// Combined: grouped bars (`bars`) and lines (`lines`) on the
    /// same categories. With [`Md3Chart::with_secondary_axis`] the lines
    /// use a y axis on the right.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn combo(categories: Vec<String>, bars: Vec<Series>, lines: Vec<Series>) -> Self {
        let split = bars.len();
        let mut series = bars;
        series.extend(lines);
        let mut chart = Self::bar(categories, series);
        chart.mutate(|data| data.line_from = Some(split));
        chart.title = UiStrings::of(Locale::default()).chart_combo.to_owned();
        chart
    }

    /// Stacking (bars and areas; ignored in the other kinds).
    pub fn with_stacking(mut self, stacking: Stacking) -> Self {
        self.mutate(|data| data.stacking = stacking);
        self
    }

    /// Orientation (bars only).
    pub fn with_orientation(mut self, orientation: Orientation) -> Self {
        self.mutate(|data| data.orientation = orientation);
        self
    }

    /// Interpolation (line and area).
    pub fn with_curve(mut self, curve: Curve) -> Self {
        self.mutate(|data| data.curve = curve);
        self
    }

    /// Bubble sizes (scatter), `sizes[series][i]`.
    pub fn with_bubble_sizes(mut self, sizes: Vec<Vec<f64>>) -> Self {
        self.mutate(|data| data.bubble_sizes = sizes);
        self
    }

    /// In the combined chart, the lines use the secondary y axis on the right.
    pub fn with_secondary_axis(mut self, secondary: bool) -> Self {
        self.mutate(|data| data.secondary = secondary);
        self
    }

    /// Empilhamento atual.
    pub fn stacking(&self) -> Stacking {
        self.stacking
    }

    /// Current orientation of the bars.
    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    /// Current interpolation of lines and areas.
    pub fn curve(&self) -> Curve {
        self.curve
    }

    /// Sets the title shown above the chart.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self.own_title = true;
        self
    }

    /// Sets the x axis scale.
    pub fn with_x_axis(mut self, axis: XAxis) -> Self {
        self.mutate(|data| data.x_axis = axis);
        self
    }

    /// Axis names (headers of the data table and of the CSV).
    pub fn with_axis_labels(mut self, x: impl Into<String>, y: impl Into<String>) -> Self {
        self.x_label = x.into();
        self.y_label = y.into();
        self
    }

    /// Fixed width (dp); without it the chart takes the width of the container.
    pub fn with_width(mut self, width: f32) -> Self {
        self.width = width.is_finite().then_some(width.max(64.0));
        self
    }

    /// Height (dp), with a minimum of 96.
    pub fn with_height(mut self, height: f32) -> Self {
        if height.is_finite() {
            self.height = height.max(96.0);
        }
        self
    }

    /// Shows or hides the legend.
    pub fn with_legend(mut self, legend: bool) -> Self {
        self.legend = legend;
        self
    }

    /// Sets the numeric format of the displayed values.
    pub fn with_number_format(mut self, format: NumberFormat) -> Self {
        self.number_format = format;
        self.own_number_format = true;
        // The number format is drawn in the plot.
        self.mutate(|_| {});
        self
    }

    /// Starts without the entry animation.
    pub fn without_entry_animation(mut self) -> Self {
        self.entry.position = 1.0;
        self.entry.velocity = 0.0;
        self
    }

    /// Entry style (default [`EntryStyle::Draw`]).
    pub fn with_entry_style(mut self, style: EntryStyle) -> Self {
        self.entry_style = style;
        self
    }

    /// Draws this chart on the CPU (texture) or on the GPU (vector scene),
    /// instead of the backend chosen by the host ([`iron_engine_core::scene::set_canvas_backend`]).
    pub fn with_canvas_backend(mut self, backend: CanvasBackend) -> Self {
        self.raster.get_mut().backend = Some(backend);
        self
    }

    /// Backend in use (the chart's or the host's).
    pub fn canvas_backend(&self) -> CanvasBackend {
        self.raster
            .borrow()
            .backend
            .unwrap_or_else(iron_engine_core::scene::canvas_backend)
    }

    // ------------------------------------------------------------- estado

    /// Entry style.
    pub fn entry_style(&self) -> EntryStyle {
        self.entry_style
    }

    /// Changes the entry style (applies to the next entry or the current one).
    pub fn set_entry_style(&mut self, style: EntryStyle) {
        if self.entry_style != style {
            self.entry_style = style;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Restarts the entry animation (no effect with reduced
    /// motion). The host must call `tick` again.
    pub fn restart_entry(&mut self) {
        if self.reduced_motion {
            return;
        }
        self.entry.position = 0.0;
        self.entry.velocity = 0.0;
        self.entry.set_target(1.0);
        self.retained.mark(Dirty::PAINT);
    }

    /// The chart kind.
    pub fn kind(&self) -> ChartKind {
        self.kind
    }

    /// The chart series.
    pub fn series(&self) -> &[Series] {
        &self.series
    }

    /// Replaces the data (the active point and the zoom are kept if still valid).
    pub fn set_series(&mut self, series: Vec<Series>) {
        self.mutate(|data| data.series = series);
    }

    /// The legend's last entry, for `rest` items that did not fit.
    pub(super) fn legend_more_text(&self, rest: usize) -> String {
        // In the singular for one.
        let template = if self.strings.is_singular(rest as f64) {
            self.strings.chart_legend_more_one
        } else {
            self.strings.chart_legend_more
        };
        fill(template, &[&rest.to_string()])
    }

    /// The texts, the default title, the number format and the
    /// pie's series name follow `ctx`'s locale, unless the app set them.
    pub(super) fn follow_locale(&mut self, ctx: &CssContext) {
        let strings = ctx.strings();
        if std::ptr::eq(strings, self.strings) {
            return;
        }
        self.locale = ctx.locale;
        if !self.own_title {
            self.title = if self.line_from.is_some() {
                strings.chart_combo.to_owned()
            } else {
                self.kind.name_in(strings).to_owned()
            };
        }
        if !self.own_number_format {
            self.number_format = NumberFormat::for_locale(ctx.locale);
        }
        let rename = self.value_name;
        self.mutate(|data| {
            data.strings = strings;
            if rename {
                if let Some(s) = data.series.first_mut() {
                    s.name = strings.chart_value.to_owned();
                }
            }
        });
    }

    /// Every change of the data goes through here: it bumps the
    /// revision (the one key of everything derived) and revalidates what
    /// the widget holds against the new data: the table ids, the active
    /// point and the zoom window. Each setter bumped the revision by hand,
    /// and only `set_series` checked the active point; the zoom window was
    /// never checked, so new data outside it left the plot blank.
    fn mutate(&mut self, change: impl FnOnce(&mut ChartData)) {
        let columns = self.columns();
        let data = self.data_mut();
        change(data);
        data.revision += 1;
        if self.columns() != columns {
            self.alloc_ids();
        }
        if let Some((s, i)) = self.active {
            if self.point(s, i).is_none() {
                self.active = None;
            }
        }
        self.view = self.view.and_then(|v| self.clamp_view(v));
        self.retained.mark(Dirty::PAINT);
        self.publish_active();
    }

    /// Active point (series, index): tooltip and active descendant.
    pub fn active(&self) -> Option<(usize, usize)> {
        self.active
    }

    /// Sets the active point; nonexistent points are discarded and the zoom window comes to show it.
    pub fn set_active(&mut self, active: Option<(usize, usize)>) {
        self.retained.mark(Dirty::PAINT);
        self.active = active.filter(|(s, i)| self.point(*s, *i).is_some());
        if let Some((s, i)) = self.active {
            self.reveal(s, i);
        }
        self.publish_active();
    }

    /// The chart writes its active point (series, index) to
    /// `signal` whenever it changes (pointer, keyboard, new data,
    /// [`Md3Chart::set_active`]), so the interface can react to it. The
    /// It is followed both ways: when the app writes another point
    /// to the signal, the chart moves its active point there (on the next
    /// tick; nothing runs while the signal is unchanged).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_active_signal(
        mut self,
        signal: iron_engine_core::core::graph::Signal<Option<(usize, usize)>>,
    ) -> Self {
        signal.set_if_changed(self.active);
        self.active_signal = Some(signal);
        let (_, bind) = iron_engine_core::core::prop::Prop::from(signal).into_parts();
        self.active_bind =
            bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT | Dirty::TICK));
        self
    }

    /// The point the app wrote to the signal, if it changed; `true`
    /// when the active point moved.
    pub(super) fn follow_active_signal(&mut self) -> bool {
        let Some(wanted) = self.active_bind.as_ref().and_then(|b| b.take()) else {
            return false;
        };
        if wanted == self.active {
            return false;
        }
        self.set_active(wanted);
        true
    }

    /// The active point to the signal, if there is one.
    pub(super) fn publish_active(&self) {
        if let Some(signal) = self.active_signal {
            signal.set_if_changed(self.active);
        }
    }

    /// Entry progress (0 to 1).
    pub fn entry_progress(&self) -> f32 {
        if self.reduced_motion {
            1.0
        } else {
            self.entry.position.clamp(0.0, 1.2)
        }
    }

    /// Zoom window (`None` = everything).
    pub fn view(&self) -> Option<View> {
        self.view
    }

    /// True when a zoom window is active.
    pub fn is_zoomed(&self) -> bool {
        self.view.is_some()
    }

    /// How many times the plot was rasterized.
    pub fn raster_count(&self) -> u64 {
        self.raster.borrow().count
    }

    /// `true` while the plot is being rasterized by the conductor's
    /// compute executor (the paint shows the previous surface meanwhile).
    pub fn is_rasterizing(&self) -> bool {
        self.raster.borrow().is_rasterizing()
    }

    /// Test hook, the same counter as [`Md3Chart::raster_count`].
    pub fn rasters_built(&self) -> u64 {
        self.raster_count()
    }

    /// Diagnostics: how many times the geometry was computed.
    #[doc(hidden)]
    pub fn geometry_count(&self) -> u64 {
        self.geometry_count.get()
    }

    /// Measurement of the last rasterization.
    pub fn last_raster(&self) -> Option<RasterInfo> {
        self.raster.borrow().info
    }
}

impl Drop for Md3Chart {
    fn drop(&mut self) {
        let raster = self.raster.get_mut();
        raster.texture.release();
        raster.anim_texture.release();
    }
}
