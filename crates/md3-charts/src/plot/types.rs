//! Axes, scales, table, labels and the [`PlotSpec`] specification.

use super::*;

// ----------------------------------------------------------------- axes

/// An axis of the frame.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum PlotAxis {
    /// No axis (neither labels nor margin).
    #[default]
    None,
    /// Numbers; the domain is rounded to the ticks.
    Linear {
        /// Lower bound of the domain.
        min: f64,
        /// Upper bound of the domain.
        max: f64,
    },
    /// UTC seconds since 1970.
    Time {
        /// Lower bound of the domain, in UTC seconds.
        min: f64,
        /// Upper bound of the domain, in UTC seconds.
        max: f64,
    },
    /// Equal bands (on y, top to bottom).
    Bands(Vec<String>),
}

/// x (bottom) and y (left) axes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlotAxes {
    /// Horizontal axis.
    pub x: PlotAxis,
    /// Vertical axis.
    pub y: PlotAxis,
}

/// Mapping of an axis to dp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AxisMap {
    /// No mapping (axis absent).
    None,
    /// Linear or time scale.
    Linear(LinearScale),
    /// Equal bands of categories.
    Bands(CategoryScale),
}

impl AxisMap {
    /// Position of `v` (the center of band `v` in the band scales).
    pub fn map(&self, v: f64) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Linear(s) => s.map(v),
            Self::Bands(b) => b.center(v.max(0.0) as usize),
        }
    }

    /// Start and width of band `i` (in linear scales, width 0).
    pub fn band(&self, i: usize) -> (f32, f32) {
        match self {
            Self::Bands(b) => b.band(i),
            other => (other.map(i as f64), 0.0),
        }
    }

    /// Value under `px` (band index in the band scales).
    pub fn invert(&self, px: f32) -> f64 {
        match self {
            Self::None => 0.0,
            Self::Linear(s) => s.invert(px),
            Self::Bands(b) => b.index_at(px) as f64,
        }
    }
}

/// Plot scales (in screen dp or local to the raster).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlotScales {
    /// Plot area, in dp.
    pub plot: LayoutRect,
    /// Mapping of the horizontal axis.
    pub x: AxisMap,
    /// Mapping of the vertical axis.
    pub y: AxisMap,
    /// Laid out right to left. A time or band x axis already runs
    /// from the right; a kind that places itself in the plot without an x
    /// axis and reads in a direction (the sankey's flow) mirrors itself.
    pub mirror: bool,
    /// The theme's chart sizes the plot was laid out with.
    pub chart: md3_design::ChartMetrics,
}

impl PlotScales {
    /// Center of the plot.
    pub fn center(&self) -> (f32, f32) {
        (
            self.plot.x + self.plot.width * 0.5,
            self.plot.y + self.plot.height * 0.5,
        )
    }
}

// ---------------------------------------------------------------- table

/// Value of a cell: number (formatted in accessibility, raw in the CSV) or
/// text.
#[derive(Debug, Clone, PartialEq)]
pub enum TableValue {
    /// Number.
    Num(f64),
    /// Text.
    Text(String),
}

/// Data table: headers (the first is the row header) and rows with
/// label and values.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DataTable {
    /// Column headers; the first is the row header.
    pub headers: Vec<String>,
    /// Rows as `(label, values)` pairs.
    pub rows: Vec<(String, Vec<TableValue>)>,
}

// --------------------------------------------------------------- labels

/// Horizontal alignment of a label relative to `x`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LabelAlign {
    /// Starts at `x`.
    Start,
    /// Centered on `x`.
    #[default]
    Center,
    /// Ends at `x`.
    End,
}

/// Text drawn on top of the plot (`y` is the vertical center).
#[derive(Debug, Clone, PartialEq)]
pub struct PlotLabel {
    /// Displayed text.
    pub text: String,
    /// Horizontal position, in dp.
    pub x: f32,
    /// Vertical position (center), in dp.
    pub y: f32,
    /// Horizontal alignment relative to `x`.
    pub align: LabelAlign,
    /// Typographic role of the text.
    pub role: TypeRole,
    /// `None` = surface text color.
    pub color: Option<Argb>,
}

impl PlotLabel {
    /// Label centered at `(x, y)` with the default typographic role.
    pub fn new(text: impl Into<String>, x: f32, y: f32) -> Self {
        Self {
            text: text.into(),
            x,
            y,
            align: LabelAlign::Center,
            role: TypeRole::LabelSmall,
            color: None,
        }
    }

    /// Sets the horizontal alignment.
    pub fn align(mut self, align: LabelAlign) -> Self {
        self.align = align;
        self
    }

    /// Sets the typographic role.
    pub fn role(mut self, role: TypeRole) -> Self {
        self.role = role;
        self
    }

    /// Sets the text color.
    pub fn color(mut self, color: Argb) -> Self {
        self.color = Some(color);
        self
    }
}

/// Measures the width (dp) of a text in a typographic role.
pub type Measure<'a> = &'a dyn Fn(&str, TypeRole) -> f32;

/// Drawing context of a kind (coordinates local to the raster).
pub struct DrawCtx<'a> {
    /// Canvas where the plot is drawn.
    pub canvas: &'a mut Canvas2D,
    /// Plot scales.
    pub scales: PlotScales,
    /// Theme used for the colors.
    pub theme: &'a ThemeManager,
    /// Progress of the `Draw` entry (0 to 1; 1 at rest and in the other
    /// styles; up to 1.2 only for a kind whose [`PlotSpec::overshoots`]).
    pub progress: f32,
    /// Pixels per dp of the raster.
    pub scale: f32,
}

impl std::fmt::Debug for DrawCtx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DrawCtx")
            .field("scales", &self.scales)
            .field("progress", &self.progress)
            .field("scale", &self.scale)
            .finish_non_exhaustive()
    }
}

// ------------------------------------------------------------------ spec

/// A chart kind of the [`Md3Plot`] frame. The navigable items form
/// a `rows × columns` grid ([`PlotSpec::dims`]); row `r` of the item is
/// row `r` of the data table.
///
/// A specification is shared with the conductor's compute executor,
/// which runs [`PlotSpec::draw`] on a worker thread when the widget lives in
/// a host; hence `Send + Sync + 'static` (plain data satisfies it).
pub trait PlotSpec: std::fmt::Debug + Send + Sync + 'static {
    /// Kind name ("Histograma"); default title and start of the summary.
    fn kind_name(&self) -> &'static str;
    /// Plot axes; default is no axes.
    fn axes(&self) -> PlotAxes {
        PlotAxes::default()
    }
    /// (rows, columns) of the navigable items.
    fn dims(&self) -> (usize, usize);
    /// Tells whether item `(r, c)` exists within [`PlotSpec::dims`].
    fn has_item(&self, r: usize, c: usize) -> bool {
        let (rows, cols) = self.dims();
        r < rows && c < cols
    }
    /// Data table equivalent to the chart.
    fn table(&self) -> DataTable;
    /// The data table with the plot's number format for the
    /// texts the kind writes itself (row labels such as intervals); the
    /// frame calls this one. Default: [`PlotSpec::table`].
    fn table_fmt(&self, _fmt: &NumberFormat) -> DataTable {
        self.table()
    }
    /// How many headers [`PlotSpec::table`] has (the row
    /// header included), without building it. `None` (the default) makes
    /// the frame build the table once for the revision and share it.
    fn column_count(&self) -> Option<usize> {
        None
    }
    /// Value column (0 = first after the label) of the item in the table.
    fn item_cell(&self, _r: usize, c: usize) -> usize {
        c
    }
    /// Item text (tooltip and node value).
    fn item_text(&self, r: usize, c: usize, fmt: &NumberFormat) -> String;
    /// Summary for screen readers.
    fn summary(&self, fmt: &NumberFormat) -> String;
    /// Legend names (empty = no legend).
    fn legend(&self) -> Vec<String> {
        Vec::new()
    }
    /// Legend names with the plot's number format (the frame
    /// calls this one). Default: [`PlotSpec::legend`].
    fn legend_fmt(&self, _fmt: &NumberFormat) -> Vec<String> {
        self.legend()
    }
    /// The kind name in `strings` (the layout's locale); the frame
    /// calls this one. Default: [`PlotSpec::kind_name`].
    fn kind_name_in(&self, _strings: &UiStrings) -> &'static str {
        self.kind_name()
    }
    /// The data table in `strings`. Default: [`PlotSpec::table_fmt`].
    fn table_in(&self, fmt: &NumberFormat, _strings: &UiStrings) -> DataTable {
        self.table_fmt(fmt)
    }
    /// The item text in `strings`. Default: [`PlotSpec::item_text`].
    fn item_text_in(&self, r: usize, c: usize, fmt: &NumberFormat, _strings: &UiStrings) -> String {
        self.item_text(r, c, fmt)
    }
    /// The summary in `strings`. Default: [`PlotSpec::summary`].
    fn summary_in(&self, fmt: &NumberFormat, _strings: &UiStrings) -> String {
        self.summary(fmt)
    }
    /// The legend names in `strings`. Default:
    /// [`PlotSpec::legend_fmt`].
    fn legend_in(&self, fmt: &NumberFormat, _strings: &UiStrings) -> Vec<String> {
        self.legend_fmt(fmt)
    }
    /// Legend color of item `i`; default is the theme palette.
    fn legend_color(&self, theme: &ThemeManager, i: usize) -> Argb {
        palette_color(theme, i)
    }
    /// Draws the plot; returns how many points/items it considered.
    fn draw(&self, cx: &mut DrawCtx<'_>) -> usize;
    /// Point (dp) of the item's marker and tooltip.
    fn anchor(&self, sc: &PlotScales, r: usize, c: usize) -> Option<(f32, f32)>;
    /// Item under the pointer.
    fn hit(&self, sc: &PlotScales, x: f32, y: f32) -> Option<(usize, usize)>;
    /// Highlighted rectangle of the active item (and the corner radius).
    fn highlight(&self, _sc: &PlotScales, _r: usize, _c: usize) -> Option<(LayoutRect, f32)> {
        None
    }
    /// Color of the active item's marker.
    fn item_color(&self, theme: &ThemeManager, _r: usize, c: usize) -> Argb {
        palette_color(theme, c)
    }
    /// Labels on top of the plot (in screen dp).
    fn labels(
        &self,
        _sc: &PlotScales,
        _theme: &ThemeManager,
        _fmt: &NumberFormat,
        _measure: Measure<'_>,
    ) -> Vec<PlotLabel> {
        Vec::new()
    }
    /// The labels in `strings` (the layout's locale); the frame
    /// calls this one. Default: [`PlotSpec::labels`].
    fn labels_in(
        &self,
        sc: &PlotScales,
        theme: &ThemeManager,
        fmt: &NumberFormat,
        measure: Measure<'_>,
        _strings: &UiStrings,
    ) -> Vec<PlotLabel> {
        self.labels(sc, theme, fmt, measure)
    }
    /// The kind draws [`DrawCtx::progress`] above 1 (the
    /// spring's overshoot) differently from 1. Default `false`: the frame
    /// clamps the progress at 1, so the overshoot frames reuse the final
    /// raster instead of drawing the same picture under new keys.
    fn overshoots(&self) -> bool {
        false
    }
    /// Radial kind (accepts `Spin`; `Grow` scales at the center).
    fn radial(&self) -> bool {
        false
    }
    /// Square, centered plot (like pie).
    fn square(&self) -> bool {
        false
    }
    /// With a frame (title, legend, margins). Without it the plot takes up everything
    /// (sparkline).
    fn chrome(&self) -> bool {
        true
    }
    /// Default height (dp), given the theme's chart sizes.
    fn default_height(&self, _chart: &md3_design::ChartMetrics) -> f32 {
        DEFAULT_HEIGHT
    }
}
