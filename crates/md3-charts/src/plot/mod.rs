//! # `Md3Plot`
//!
//! Common frame for the new chart kinds (histogram, box plot,
//! sparkline, gauge, heatmap, radar, candlestick, funnel, treemap,
//! sankey and gantt). Each kind is a [`PlotSpec`] (data, layout and drawing);
//! the [`Md3Plot`] frame takes care of the rest with the same contract as
//! [`crate::Md3Chart`]:
//!
//! * **Drawing**: the plot is rasterized on the [`Canvas2D`] and cached by key
//!   (data, size, theme, progress); hovering the mouse does not rasterize.
//! * **Axes** ([`PlotAxes`]): linear and time with "nice" ticks or category
//!   bands, on x (bottom) and on y (left, top to bottom).
//! * **Entry** ([`EntryStyle`]): `Draw` (the kind draws at the progress; one
//!   raster per frame), `Fade`, `Wipe` and `Grow` (the final raster on the GPU) and
//!   `Spin` (radial kinds only; in the others it falls back to `Draw`). Reduced motion
//!   skips the entry; `tick` only asks for frames during the entry.
//! * **Accessibility**: focusable `Group` node with a summary; hidden data table
//!   (`Table`, `ColumnHeader`, `Row`, `RowHeader`, `Cell`) with a window
//!   around the active item; Left/Right walk through the items,
//!   Up/Down switch column (series), Home/End, PageUp/PageDown; the
//!   active item is the active descendant and the same text goes to the tooltip.
//! * **Export**: [`Md3Plot::export_csv`] (the same table) and, with the
//!   `image-png` feature, `Md3Plot::export_png`.
//!
//! No RTL: like `Md3Chart`, the axes do not mirror.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, NumberFormat, UiStrings};
use iron_engine_core::scene::canvas::{Canvas2D, CanvasColor};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::paint::PaintCommand;
use iron_engine_core::scene::CanvasBackend;
use iron_engine_core::text::layout::TextLayout;
use md3_design::color::{Argb, Hct};
use md3_design::motion::spring::{SpringPreset, SpringSolver};

use crate::chart::{EntryStyle, RasterInfo, DEFAULT_HEIGHT};
use crate::scale::{
    format_time_in, nice_ticks, tick_decimals, time_ticks, CategoryScale, LinearScale,
};
use crate::surface::{LayerSpec, PlotSurface, SurfaceSlot, WakeCell};

const PAD: f32 = 8.0;
const TITLE_DP: f32 = 28.0;
const LEGEND_DP: f32 = 24.0;
const X_LABELS_DP: f32 = 20.0;
const SWATCH_DP: f32 = 10.0;
const TABLE_WINDOW: usize = 21;

mod geometry;
mod interaction;
mod palette;
#[cfg(test)]
mod r75_tests;
mod render;
mod types;
mod widget;

use geometry::PlotGeo;
pub(crate) use palette::sequential_pair;
pub use palette::{on_color, palette_color, sequential_color, PALETTE_SIZE, SEQUENTIAL_STEPS};
pub use types::{
    AxisMap, DataTable, DrawCtx, LabelAlign, Measure, PlotAxes, PlotAxis, PlotLabel, PlotScales,
    PlotSpec, TableValue,
};

/// A kind label as painted: the label, its text shared with
/// the draw command, and its shaped width.
#[derive(Debug)]
struct KindLabel {
    label: PlotLabel,
    text: Arc<str>,
    width: f32,
}

#[derive(Debug, Default)]
struct PlotRaster {
    key: u64,
    texture: SurfaceSlot,
    /// Backend chosen for this chart (`None` = the host's).
    backend: Option<CanvasBackend>,
    info: Option<RasterInfo>,
    count: u64,
}

/// Generic chart over a [`PlotSpec`] (see the module).
#[derive(Debug)]
pub struct Md3Plot<S: PlotSpec> {
    id: WidgetId,
    table_id: WidgetId,
    header_ids: Vec<WidgetId>,
    cell_ids: Vec<WidgetId>,
    /// Shared with the rasterization job (no copy of the data).
    spec: Arc<S>,
    /// Host wakeup; with it the CPU rasterization is a conductor job.
    wake: WakeCell,
    /// The theme handed to the rasterization job (one copy per theme).
    job_theme: crate::surface::JobTheme,
    title: String,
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
    revision: u64,
    /// The texts of the layout's locale, and what the app set
    /// itself (the rest follows the locale).
    strings: &'static UiStrings,
    /// The layout's locale (the CSV's export table).
    locale: Locale,
    own_title: bool,
    own_number_format: bool,
    /// Laid out right to left.
    rtl: bool,
    /// Where the plot writes its active item (see
    /// [`Md3Plot::with_active_signal`]).
    active_signal: Option<iron_engine_core::core::graph::Signal<Option<(usize, usize)>>>,
    /// What the app writes to that signal; the widget follows it.
    active_bind: Option<iron_engine_core::core::prop::Bind<Option<(usize, usize)>>>,
    raster: RefCell<PlotRaster>,
    geo_cache: RefCell<Option<(u64, Rc<PlotGeo>)>>,
    /// Data table and summary of the last revision (accessibility and CSV).
    table_cache: RefCell<Option<(u64, Rc<DataTable>)>>,
    summary_cache: RefCell<Option<(u64, String)>>,
    /// The kind's labels with their shaped widths, keyed
    /// by the geometry and the theme (the metrics clear it in `layout`).
    label_cache: RefCell<Option<(u64, Rc<[KindLabel]>)>>,
    tip_counts: Cell<(usize, usize)>,
    retained: Retained,
}

impl<S: PlotSpec> Md3Plot<S> {
    /// Creates the chart for the `spec` specification, with the default entry animation.
    pub fn new(spec: S) -> Self {
        let mut entry = SpringSolver::new(0.0, SpringPreset::SlowSpatial);
        entry.set_target(1.0);
        let mut plot = Self {
            id: WidgetId::next(),
            table_id: WidgetId::next(),
            header_ids: Vec::new(),
            cell_ids: Vec::new(),
            title: spec
                .kind_name_in(UiStrings::of(Locale::default()))
                .to_owned(),
            height: spec.default_height(),
            spec: Arc::new(spec),
            wake: WakeCell::default(),
            job_theme: crate::surface::JobTheme::default(),
            width: None,
            legend: true,
            number_format: NumberFormat::for_locale(Locale::default()),
            metrics: UiMetrics::default(),
            entry,
            entry_style: EntryStyle::Draw,
            reduced_motion: false,
            active: None,
            focused: false,
            revision: 0,
            strings: UiStrings::of(Locale::default()),
            locale: Locale::default(),
            own_title: false,
            own_number_format: false,
            rtl: false,
            active_signal: None,
            active_bind: None,
            raster: RefCell::new(PlotRaster::default()),
            geo_cache: RefCell::new(None),
            table_cache: RefCell::new(None),
            summary_cache: RefCell::new(None),
            label_cache: RefCell::new(None),
            tip_counts: Cell::new((0, 0)),
            retained: Retained::new(),
        };
        plot.alloc_ids();
        plot
    }

    /// Sets the title shown above the plot.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self.own_title = true;
        self
    }

    /// Fixed width (dp); without it the plot takes the width of the container.
    pub fn with_width(mut self, width: f32) -> Self {
        let min = if self.spec.chrome() { 64.0 } else { 8.0 };
        self.width = width.is_finite().then_some(width.max(min));
        self
    }

    /// Height (dp), limited to the minimum of the chart kind.
    pub fn with_height(mut self, height: f32) -> Self {
        if height.is_finite() {
            let min = if self.spec.chrome() { 96.0 } else { 8.0 };
            self.height = height.max(min);
        }
        self
    }

    /// Shows or hides the legend.
    pub fn with_legend(mut self, legend: bool) -> Self {
        self.legend = legend;
        self
    }

    /// Sets the numeric format used in the displayed values.
    pub fn with_number_format(mut self, format: NumberFormat) -> Self {
        self.number_format = format;
        self.own_number_format = true;
        self.revision += 1;
        self
    }

    /// The plot writes its active item (row, column) to `signal`
    /// whenever it changes (pointer, keyboard, new data,
    /// [`Md3Plot::set_active`]), so the interface can react to it. The
    /// It is followed both ways: when the app writes another item
    /// to the signal, the plot moves its active item there (on the next
    /// tick; nothing runs while the signal is unchanged).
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

    /// The active item to the signal, if there is one.
    pub(super) fn publish_active(&self) {
        if let Some(signal) = self.active_signal {
            signal.set_if_changed(self.active);
        }
    }

    /// The texts, the default title and the number format follow
    /// `ctx`'s locale, unless the app set them (they were pt-BR whatever
    /// the locale).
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

    /// The layout's direction; a change is a new revision (the
    /// geometry, the raster and the labels read it).
    pub(super) fn follow_direction(&mut self, ctx: &CssContext) {
        let rtl = ctx.is_rtl();
        if rtl != self.rtl {
            self.rtl = rtl;
            self.revision += 1;
            self.retained.mark(Dirty::PAINT);
        }
    }

    pub(super) fn follow_locale(&mut self, ctx: &CssContext) {
        let strings = ctx.strings();
        if std::ptr::eq(strings, self.strings) {
            return;
        }
        self.strings = strings;
        self.locale = ctx.locale;
        if !self.own_title {
            self.title = self.spec.kind_name_in(strings).to_owned();
        }
        if !self.own_number_format {
            self.number_format = NumberFormat::for_locale(ctx.locale);
        }
        self.revision += 1;
        self.retained.mark(Dirty::PAINT);
    }

    /// Turns off the entry animation, showing the plot already in the final state.
    pub fn without_entry_animation(mut self) -> Self {
        self.entry.position = 1.0;
        self.entry.velocity = 0.0;
        self
    }

    /// Sets the entry animation style.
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

    /// Entry animation style.
    pub fn entry_style(&self) -> EntryStyle {
        self.entry_style
    }

    /// Changes the entry animation style and marks the plot for repaint.
    pub fn set_entry_style(&mut self, style: EntryStyle) {
        if self.entry_style != style {
            self.entry_style = style;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Restarts the entry (no effect with reduced motion).
    pub fn restart_entry(&mut self) {
        if self.reduced_motion {
            return;
        }
        self.entry.position = 0.0;
        self.entry.velocity = 0.0;
        self.entry.set_target(1.0);
        self.retained.mark(Dirty::PAINT);
    }

    /// The current data specification.
    pub fn spec(&self) -> &S {
        &self.spec
    }

    /// Replaces the data (the active item is kept if it still exists).
    pub fn set_spec(&mut self, spec: S) {
        self.spec = Arc::new(spec);
        self.revision += 1;
        self.retained.mark(Dirty::PAINT);
        self.alloc_ids();
        if let Some((r, c)) = self.active {
            if !self.spec.has_item(r, c) {
                self.active = None;
            }
        }
        self.publish_active();
    }

    /// The current title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Active item as `(row, column)`, if any.
    pub fn active(&self) -> Option<(usize, usize)> {
        self.active
    }

    /// Sets the active item; an item that does not exist is discarded.
    pub fn set_active(&mut self, active: Option<(usize, usize)>) {
        self.retained.mark(Dirty::PAINT);
        self.active = active.filter(|(r, c)| self.spec.has_item(*r, *c));
        self.publish_active();
    }

    /// Entry animation progress, limited to 0 to 1.2 (1 with reduced motion).
    pub fn entry_progress(&self) -> f32 {
        if self.reduced_motion {
            1.0
        } else {
            self.entry.position.clamp(0.0, 1.2)
        }
    }

    /// `true` while the plot is being rasterized by the conductor's
    /// compute executor (the paint shows the previous surface meanwhile).
    pub fn is_rasterizing(&self) -> bool {
        self.raster.borrow().texture.pending_key().is_some()
    }

    /// How many times the plot was rasterized.
    pub fn rasters_built(&self) -> u64 {
        self.raster.borrow().count
    }

    /// Information about the last rasterization, if any.
    pub fn last_raster(&self) -> Option<RasterInfo> {
        self.raster.borrow().info
    }

    /// Formats a value with the chart's numeric format.
    pub fn format_value(&self, v: f64) -> String {
        self.number_format.format(v)
    }

    /// Text of the active item.
    pub fn active_text(&self) -> Option<String> {
        let (r, c) = self.active?;
        Some(
            self.spec
                .item_text_in(r, c, &self.number_format, self.strings),
        )
    }

    /// Textual summary of the chart for screen readers.
    pub fn summary(&self) -> String {
        let mut cache = self.summary_cache.borrow_mut();
        match cache.as_ref() {
            Some((rev, s)) if *rev == self.revision => s.clone(),
            _ => {
                let s = self.spec.summary_in(&self.number_format, self.strings);
                *cache = Some((self.revision, s.clone()));
                s
            }
        }
    }

    /// Data table (the same as the accessibility one).
    pub fn data_table(&self) -> DataTable {
        (*self.table()).clone()
    }

    /// Data table per revision: the accessibility tree reads only the
    /// window around the active item and does not rebuild it every frame.
    fn table(&self) -> Rc<DataTable> {
        let mut cache = self.table_cache.borrow_mut();
        match cache.as_ref() {
            Some((rev, t)) if *rev == self.revision => Rc::clone(t),
            _ => {
                let t = Rc::new(self.spec.table_in(&self.number_format, self.strings));
                *cache = Some((self.revision, Rc::clone(&t)));
                t
            }
        }
    }

    /// CSV (RFC 4180, comma and decimal point) of the data table.
    /// Dates in ISO 8601, the same in every locale (the texts stay in the
    /// layout's locale).
    pub fn export_csv(&self) -> String {
        let quote = |s: &str| {
            if s.contains([',', '"', '\n', '\r']) {
                format!("\"{}\"", s.replace('"', "\"\""))
            } else {
                s.to_owned()
            }
        };
        let t = self
            .spec
            .table_in(&self.number_format, UiStrings::of_export(self.locale));
        let mut out = t
            .headers
            .iter()
            .map(|h| quote(h))
            .collect::<Vec<_>>()
            .join(",");
        out.push_str("\r\n");
        for (label, values) in &t.rows {
            out.push_str(&quote(label));
            for v in values {
                out.push(',');
                match v {
                    TableValue::Num(n) => out.push_str(&format!("{n}")),
                    TableValue::Text(s) => out.push_str(&quote(s)),
                }
            }
            out.push_str("\r\n");
        }
        out
    }

    /// PNG (RGBA) of the plot at `width` × `height` dp at 1 px per dp, over the
    /// theme's surface (no texts).
    #[cfg(feature = "image-png")]
    pub fn export_png(
        &self,
        width: f32,
        height: f32,
        theme: &ThemeManager,
    ) -> Result<Vec<u8>, iron_engine_core::image::ImageError> {
        let rect = LayoutRect::new(0.0, 0.0, width.max(1.0), height.max(1.0));
        let geo = self.compute_geo(rect);
        let local = LayoutRect::new(0.0, 0.0, geo.plot.width, geo.plot.height);
        let mut canvas = Canvas2D::new(local.width.max(1.0), local.height.max(1.0), 1.0);
        canvas.clear(CanvasColor::from_argb(theme.scheme().surface.0));
        self.draw_into(&mut canvas, &geo, theme, 1.0, self.entry_progress());
        let (w, h) = canvas.size_px();
        let mut rgba = canvas.pixels().to_vec();
        for px in rgba.as_chunks_mut::<4>().0 {
            let a = px[3];
            if a != 0 && a != 255 {
                for c in &mut px[..3] {
                    *c = ((*c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
                }
            }
        }
        iron_engine_core::image::encode_png_rgba(w, h, &rgba)
    }

    /// Item under `(x, y)` (dp) in `rect`.
    pub fn hit(&self, rect: LayoutRect, x: f32, y: f32) -> Option<(usize, usize)> {
        let geo = self.geo(rect);
        let p = geo.plot;
        if x < p.x - 4.0 || x > p.x + p.width + 4.0 || y < p.y - 4.0 || y > p.y + p.height + 4.0 {
            return None;
        }
        self.spec.hit(&geo.scales(), x, y)
    }

    /// Point (dp) of item `(r, c)` in `rect`.
    pub fn anchor(&self, rect: LayoutRect, r: usize, c: usize) -> Option<(f32, f32)> {
        let geo = self.geo(rect);
        self.spec.anchor(&geo.scales(), r, c)
    }

    /// Plot rectangle in `rect`.
    pub fn plot_rect(&self, rect: LayoutRect) -> LayoutRect {
        self.geo(rect).plot
    }

    /// Id of the hidden data table.
    pub fn table_id(&self) -> WidgetId {
        self.table_id
    }

    /// Id of the cell of item `(r, c)` in the hidden table (inside the window).
    pub fn value_cell_id(&self, r: usize, c: usize) -> Option<WidgetId> {
        self.table_rows_window()
            .contains(&r)
            .then(|| self.cell_id(r, 1 + self.spec.item_cell(r, c)))
            .flatten()
    }

    // ------------------------------------------------------------ interno

    /// The kinds count their columns without the table; for
    /// another spec the table is built once for the revision and shared with
    /// the accessibility and CSV reads (it was built here and thrown away).
    fn columns(&self) -> usize {
        self.spec
            .column_count()
            .unwrap_or_else(|| self.table().headers.len())
            .max(1)
    }

    fn alloc_ids(&mut self) {
        let cols = self.columns();
        if self.header_ids.len() == cols {
            return;
        }
        self.header_ids = (0..cols).map(|_| WidgetId::next()).collect();
        self.cell_ids = (0..TABLE_WINDOW * (cols + 1))
            .map(|_| WidgetId::next())
            .collect();
    }

    fn table_rows_window(&self) -> std::ops::Range<usize> {
        let rows = self.spec.dims().0;
        let center = self.active.map(|a| a.0).unwrap_or(0);
        let start = center
            .saturating_sub(TABLE_WINDOW / 2)
            .min(rows.saturating_sub(TABLE_WINDOW));
        start..(start + TABLE_WINDOW).min(rows)
    }

    fn cell_id(&self, row: usize, col: usize) -> Option<WidgetId> {
        let cols = self.header_ids.len() + 1;
        self.cell_ids
            .get((row % TABLE_WINDOW) * cols + col)
            .copied()
    }
}

impl<S: PlotSpec> Drop for Md3Plot<S> {
    fn drop(&mut self) {
        self.raster.get_mut().texture.release();
    }
}

/// Finite minimum and maximum of values (`None` if empty).
pub(crate) fn extent(values: impl IntoIterator<Item = f64>) -> Option<(f64, f64)> {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in values {
        if v.is_finite() {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    (lo <= hi).then_some((lo, hi))
}

/// Percentage with up to one decimal place in the plot's format.
///
/// It took no format and always wrote the default locale.
pub(crate) fn pct(fmt: &NumberFormat, v: f64) -> String {
    fmt.clone().with_fraction_digits(0, 1).format(v)
}

/// `n` in `one` when it is exactly 1, in `other` otherwise (both
/// templates take the count as `{0}`).
/// `one` or `other` filled with `n`, by `strings`' plural rule
/// (not a plain `n == 1` check).
pub(crate) fn count_phrase(strings: &UiStrings, n: usize, one: &str, other: &str) -> String {
    let template = if strings.is_singular(n as f64) {
        one
    } else {
        other
    };
    fill(template, &[&n.to_string()])
}

/// Where `v` sits in `[lo, hi]` (0 to 1 inside), without
/// overflow: `hi - lo` is infinite for a range such as ±1e308, so both are
/// halved first. Non-finite inputs and an empty range give `None`.
pub(crate) fn unit(v: f64, lo: f64, hi: f64) -> Option<f64> {
    let span = hi * 0.5 - lo * 0.5;
    let t = (v * 0.5 - lo * 0.5) / span;
    (span > 0.0 && t.is_finite()).then_some(t)
}

/// The midpoint of `a` and `b` without overflow.
pub(crate) fn mid(a: f64, b: f64) -> f64 {
    a * 0.5 + b * 0.5
}
