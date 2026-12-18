//! # md3-charts
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-core` (canvas, scene, theme, locale)
//! (chart color roles).
//!
//! Material 3 charts on the 2D canvas (`iron_engine_core::scene::Canvas2D`):
//! line, area, grouped bars, scatter, pie and donut in a single widget,
//! [`Md3Chart`]. Linear, time and category scales with "nice" ticks
//! ([`scale`]); legend; tooltip; spring entry; colors by the theme's HCT;
//! summary and a hidden, navigable data table for screen readers; zoom and
//! pan by mouse and keyboard; CSV export and, with the `image-png` feature, PNG.
//!
//! The crate has no dependencies of its own beyond those of the workspace and sits behind
//! the `charts` feature of the `iron-engine-ui` facade (off by default).
//!
//! ```
//! use md3_charts::{Md3Chart, Series};
//! let chart = Md3Chart::line(vec![Series::from_values("Revenue", &[3.0, 5.0, 4.0])])
//!     .with_title("Revenue per month");
//! assert!(chart.summary().contains("Revenue"));
//! ```
#![forbid(unsafe_code)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

pub mod boxplot;
pub mod candlestick;
pub mod chart;
pub mod funnel;
pub mod gantt;
mod memo;
pub mod sankey;
mod surface;
pub mod treemap;

pub use gantt::{Gantt, GanttTask, Md3Gantt};
pub use sankey::{Md3Sankey, Sankey, SankeyLink};

pub use candlestick::{Candle, CandleStyle, Candlestick, Md3Candlestick};
pub use funnel::{Funnel, Md3Funnel};
pub use treemap::{Md3Treemap, Treemap, TreemapNode};
pub mod gauge;
pub mod heatmap;
pub mod histogram;
pub mod plot;
pub mod radar;
pub mod scale;
pub mod sparkline;

pub use boxplot::{BoxPlot, BoxStats, Md3BoxPlot};
pub use gauge::{Gauge, GaugeRange, Md3Gauge};
pub use heatmap::{Heatmap, Md3Heatmap};
pub use histogram::{Histogram, HistogramBin, Md3Histogram};
pub use plot::{
    on_color, palette_color, sequential_color, AxisMap, DataTable, DrawCtx, LabelAlign, Md3Plot,
    PlotAxes, PlotAxis, PlotLabel, PlotScales, PlotSpec, TableValue,
};
pub use radar::{Md3Radar, Radar};
pub use sparkline::{Md3Sparkline, Sparkline, SPARKLINE_HEIGHT};

pub use chart::{
    ChartGeometry, ChartKind, Curve, EntryStyle, Md3Chart, Orientation, RasterInfo, Series,
    Stacking, View, XAxis, DEFAULT_HEIGHT, RASTER_SCALE,
};
pub use scale::{nice_ticks, CategoryScale, LinearScale, Ticks, TimeUnit};
pub use surface::rasters_offloaded;
