//! "Charts" page: `md3-charts` on the 2D canvas. Time line with 10,000
//! points, area, grouped bars, scatter with zoom and pan, pie and donut.
//! Public APIs only.
//!
//! Variations: stacked bars, 100 % bars, horizontal bars (plain and
//! stacked), stacked area, step and smoothed lines, bubbles, and a combined
//! bar and line chart with a secondary axis.
//!
//! Also: a Sankey diagram (household budget) and a Gantt chart (project with
//! progress, milestone and dependencies).
//!
//! Also: histogram, box plot, gauge (with ranges and threshold), heatmap
//! (day × hour), radar (2 series), a row of labeled sparklines and a grid
//! with a sparkline column.
//!
//! The data is deterministic (no clock and no system randomness), so the
//! first frame is always the same.

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{line_cell, section, Playground};
use iron_engine_ui::charts::{
    Candle, Curve, EntryStyle, GanttTask, Gauge, GaugeRange, Md3BoxPlot, Md3Candlestick, Md3Chart,
    Md3Funnel, Md3Gantt, Md3Gauge, Md3Heatmap, Md3Histogram, Md3Radar, Md3Sankey, Md3Sparkline,
    Md3Treemap, SankeyLink, Series, Stacking, TreemapNode, XAxis, DEFAULT_HEIGHT,
};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::prelude::{
    DynamicView, Md3SegmentedButton, SegmentedButtonMode, SegmentedButtonSegment, Signal,
};
use iron_engine_ui::render::{canvas_backend, set_canvas_backend, CanvasBackend};
use iron_engine_ui::widgets::{
    CellValue, Column, ColumnWidth, Md3DataGrid, Md3Deferred, Md3Switch, VecRowProvider,
};

pub const PAGE: Page = Page::new("charts_r9",build_charts_r9_demo,GallerySection::Components,"Charts and drawing","Charts","A line with 10,000 points, area, bars, scatter with zoom, pie and donut, and a navigable table.","let chart = Md3Chart::line(vec![Series::from_values(\"Revenue\", &[3.0, 5.0, 4.0])])\n    .with_title(\"Revenue\")\n    .with_x_axis(XAxis::Linear);\nlet pie = Md3Chart::pie(labels, &[42.0, 28.0, 30.0]);\nlet csv = chart.export_csv();").with_a11y(keys::CHARTS).with_playground(build_chart_playground);

/// Points of the long series.
pub const LONG_SERIES_POINTS: usize = 10_000;

/// January 1, 2026, 00:00 UTC.
const JAN_2026: f64 = 1_767_225_600.0;

/// Linear congruential generator (deterministic) in `[0, 1)`.
fn lcg(seed: &mut u64) -> f64 {
    *seed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    (*seed >> 11) as f64 / (1u64 << 53) as f64
}

fn months() -> Vec<String> {
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
}

/// Time line: 10,000 readings, one every 15 minutes, and the daily average.
pub fn long_line_chart() -> Md3Chart {
    let mut seed = 7u64;
    let mut level = 20.0;
    let readings: Vec<(f64, f64)> = (0..LONG_SERIES_POINTS)
        .map(|i| {
            let t = JAN_2026 + i as f64 * 900.0;
            let day = (i as f64 / 96.0 * std::f64::consts::TAU).sin() * 4.0;
            level += (lcg(&mut seed) - 0.5) * 0.6;
            level = level.clamp(12.0, 28.0);
            (t, (level + day * 0.5).round_to(1))
        })
        .collect();
    let daily: Vec<(f64, f64)> = readings
        .chunks(96)
        .map(|c| {
            let avg = c.iter().map(|p| p.1).sum::<f64>() / c.len() as f64;
            (c[c.len() / 2].0, avg.round_to(1))
        })
        .collect();
    Md3Chart::line(vec![
        Series::new("Reading", readings),
        Series::new("Daily average", daily),
    ])
    .with_title(tr("Temperature (10,000 points)"))
    .with_x_axis(XAxis::Time)
    .with_axis_labels(tr("Date and time"), "°C")
    .with_height(300.0)
}

trait RoundTo {
    fn round_to(self, decimals: i32) -> f64;
}

impl RoundTo for f64 {
    fn round_to(self, decimals: i32) -> f64 {
        let k = 10f64.powi(decimals);
        (self * k).round() / k
    }
}

fn area_chart() -> Md3Chart {
    Md3Chart::area(vec![
        Series::from_values("Visits", &[120.0, 180.0, 150.0, 220.0, 260.0, 240.0, 300.0]),
        Series::from_values("Sign-ups", &[20.0, 35.0, 30.0, 60.0, 72.0, 64.0, 90.0]),
    ])
    .with_title(tr("Visits and sign-ups per week"))
    .with_axis_labels(tr("Week"), tr("Total"))
}

fn bar_chart() -> Md3Chart {
    Md3Chart::bar(
        months(),
        vec![
            Series::from_values("2025", &[12.0, 15.0, 9.0, 18.0, 21.0, 17.0]),
            Series::from_values("2026", &[14.0, 19.0, 13.0, 22.0, 25.0, 23.0]),
        ],
    )
    .with_title(tr("Sales per month (thousands)"))
    .with_axis_labels(tr("Month"), tr("Sales"))
}

fn scatter_chart() -> Md3Chart {
    let mut seed = 42u64;
    let mut cluster = |cx: f64, cy: f64, n: usize| -> Vec<(f64, f64)> {
        (0..n)
            .map(|_| {
                let (a, b) = (lcg(&mut seed), lcg(&mut seed));
                let r = (-2.0 * (a.max(1e-9)).ln()).sqrt();
                let t = b * std::f64::consts::TAU;
                (
                    (cx + r * t.cos() * 6.0).round_to(1),
                    (cy + r * t.sin() * 4.0).round_to(1),
                )
            })
            .collect()
    };
    let a = cluster(40.0, 30.0, 150);
    let b = cluster(65.0, 55.0, 150);
    Md3Chart::scatter(vec![Series::new("Group A", a), Series::new("Group B", b)])
        .with_title(tr("Height × weight (zoom: Ctrl+wheel, +/-, drag)"))
        .with_axis_labels(tr("Height"), tr("Weight"))
}

/// Entry styles offered in the picker (order = segment index).
const ENTRY_STYLES: [(EntryStyle, &str); 5] = [
    (EntryStyle::Draw, "Draw (default)"),
    (EntryStyle::Wipe, "Reveal"),
    (EntryStyle::Fade, "Fade"),
    (EntryStyle::Grow, "Grow"),
    (EntryStyle::Spin, "Spin"),
];

fn entry_style_at(index: usize) -> EntryStyle {
    ENTRY_STYLES
        .get(index)
        .map_or(EntryStyle::Draw, |(style, _)| *style)
}

fn regions() -> Vec<String> {
    ["North", "South", "East", "West"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
}

fn stacked_bar_chart() -> Md3Chart {
    Md3Chart::stacked_bar(
        regions(),
        vec![
            Series::from_values("Retail", &[40.0, 32.0, 28.0, 36.0]),
            Series::from_values("Wholesale", &[22.0, 18.0, 25.0, 15.0]),
            Series::from_values("Online", &[12.0, 20.0, 14.0, 24.0]),
        ],
    )
    .with_title(tr("Sales per region (stacked)"))
    .with_axis_labels(tr("Region"), tr("Sales (thousands)"))
}

fn percent_bar_chart() -> Md3Chart {
    Md3Chart::percent_bar(
        regions(),
        vec![
            Series::from_values("Retail", &[40.0, 32.0, 28.0, 36.0]),
            Series::from_values("Wholesale", &[22.0, 18.0, 25.0, 15.0]),
            Series::from_values("Online", &[12.0, 20.0, 14.0, 24.0]),
        ],
    )
    .with_title(tr("Channel mix per region (100 %)"))
    .with_axis_labels(tr("Region"), tr("Market share"))
}

fn horizontal_bar_chart() -> Md3Chart {
    Md3Chart::horizontal_bar(
        vec![
            "Coffee".to_owned(),
            "Tea".to_owned(),
            "Cocoa".to_owned(),
            "Mate".to_owned(),
        ],
        vec![Series::from_values("Sales", &[34.0, 22.0, 18.0, 11.0])],
    )
    .with_title(tr("Sales per product (horizontal)"))
    .with_axis_labels(tr("Product"), tr("Sales (thousands)"))
}

fn horizontal_stacked_bar_chart() -> Md3Chart {
    Md3Chart::horizontal_bar(
        vec![
            "Coffee".to_owned(),
            "Tea".to_owned(),
            "Cocoa".to_owned(),
            "Mate".to_owned(),
        ],
        vec![
            Series::from_values("Store", &[20.0, 14.0, 10.0, 6.0]),
            Series::from_values("Market", &[14.0, 8.0, 8.0, 5.0]),
        ],
    )
    .with_stacking(Stacking::Stacked)
    .with_title(tr("Sales per product and channel (horizontal stacked)"))
    .with_axis_labels(tr("Product"), tr("Sales (thousands)"))
}

fn stacked_area_chart() -> Md3Chart {
    Md3Chart::stacked_area(vec![
        Series::from_values("Organic", &[300.0, 340.0, 320.0, 380.0, 410.0, 390.0]),
        Series::from_values("Ads", &[120.0, 150.0, 180.0, 170.0, 200.0, 230.0]),
        Series::from_values("Referrals", &[60.0, 55.0, 70.0, 80.0, 75.0, 95.0]),
    ])
    .with_title(tr("Traffic by source (stacked area)"))
    .with_axis_labels(tr("Month"), tr("Visits"))
}

fn step_line_chart() -> Md3Chart {
    Md3Chart::line(vec![
        Series::from_values("Stock", &[120.0, 120.0, 95.0, 95.0, 140.0, 140.0, 110.0]),
        Series::from_values("Minimum", &[60.0, 60.0, 60.0, 60.0, 60.0, 60.0, 60.0]),
    ])
    .with_curve(Curve::Step)
    .with_title(tr("Weekly stock (steps)"))
    .with_axis_labels(tr("Week"), tr("Units"))
}

fn smooth_line_chart() -> Md3Chart {
    Md3Chart::line(vec![Series::from_values(
        "Average temperature",
        &[14.0, 16.5, 19.0, 22.5, 24.0, 21.0, 17.5, 15.0],
    )])
    .with_curve(Curve::Smooth)
    .with_title(tr("Average temperature (smoothed)"))
    .with_axis_labels(tr("Month"), "°C")
}

fn bubble_chart() -> Md3Chart {
    let sizes = vec![vec![8.0, 14.0, 5.0, 11.0], vec![6.0, 3.0, 9.0, 12.0]];
    Md3Chart::bubble(
        vec![
            Series::new(
                "Product A",
                vec![(12.0, 40.0), (25.0, 55.0), (33.0, 30.0), (48.0, 62.0)],
            ),
            Series::new(
                "Product B",
                vec![(15.0, 22.0), (28.0, 18.0), (40.0, 46.0), (52.0, 35.0)],
            ),
        ],
        sizes,
    )
    .with_title(tr("Price × rating (bubbles: size = sales)"))
    .with_axis_labels(tr("Price"), tr("Rating"))
}

fn combo_chart() -> Md3Chart {
    Md3Chart::combo(
        months(),
        vec![Series::from_values(
            "Revenue",
            &[42.0, 47.0, 39.0, 55.0, 61.0, 58.0],
        )],
        vec![Series::from_values(
            "Target",
            &[45.0, 45.0, 50.0, 50.0, 55.0, 60.0],
        )],
    )
    .with_secondary_axis(true)
    .with_title(tr("Revenue and target (combined)"))
    .with_axis_labels(tr("Month"), tr("Revenue (thousands)"))
}

/// Narrowest chart of a pair: below it the second one goes to the next line.
const PAIR_MIN_DP: f32 = 320.0;

/// Pair of charts side by side, like the pie and the donut.
fn chart_pair(style: EntryStyle, first: Md3Chart, second: Md3Chart) -> Box<dyn Widget> {
    plot_pair(
        first.with_entry_style(style),
        second.with_entry_style(style),
    )
}

/// Pair of chart widgets that share the line, or one under the other where two
/// do not fit.
fn plot_pair(first: impl Widget + 'static, second: impl Widget + 'static) -> Box<dyn Widget> {
    let mut row = wrap_row(16.0);
    row.add_child(line_cell(PAIR_MIN_DP, first));
    row.add_child(line_cell(PAIR_MIN_DP, second));
    Box::new(row)
}

/// The page charts built with `style`. Changing the style rebuilds this
/// list (`DynamicView`), which restarts the entry of each chart.
fn chart_rows(style: EntryStyle) -> Vec<Box<dyn Widget>> {
    let mut rows: Vec<Box<dyn Widget>> = vec![
        Box::new(long_line_chart().with_entry_style(style)),
        Box::new(area_chart().with_entry_style(style)),
        Box::new(bar_chart().with_entry_style(style)),
        Box::new(scatter_chart().with_entry_style(style)),
    ];
    rows.push(chart_pair(style, stacked_bar_chart(), percent_bar_chart()));
    rows.push(chart_pair(
        style,
        horizontal_bar_chart(),
        horizontal_stacked_bar_chart(),
    ));
    rows.push(Box::new(stacked_area_chart().with_entry_style(style)));
    rows.push(chart_pair(style, step_line_chart(), smooth_line_chart()));
    rows.push(chart_pair(style, bubble_chart(), combo_chart()));

    let mut row = wrap_row(16.0);
    let labels = || {
        ["Documents", "Images", "Videos", "Others"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect::<Vec<_>>()
    };
    row.add_child(line_cell(
        PAIR_MIN_DP,
        Md3Chart::pie(labels(), &[42.0, 28.0, 15.0, 9.0])
            .with_entry_style(style)
            .with_title(tr("Storage")),
    ));
    row.add_child(line_cell(
        PAIR_MIN_DP,
        Md3Chart::donut(labels(), &[12.0, 30.0, 45.0, 13.0])
            .with_entry_style(style)
            .with_title(tr("Traffic")),
    ));
    rows.push(Box::new(row));

    // Histogram, box plot, gauge, heatmap and radar.
    rows.push(Box::new(histogram_chart().with_entry_style(style)));
    rows.push(plot_pair(
        box_plot_chart().with_entry_style(style),
        heatmap_chart().with_entry_style(style),
    ));
    rows.push(plot_pair(
        gauge_chart().with_entry_style(style),
        radar_chart().with_entry_style(style),
    ));
    rows.push(sparkline_row(style));
    rows.push(Box::new(sparkline_grid()));

    // Candlestick, funnel and treemap.
    rows.push(Box::new(candlestick_chart().with_entry_style(style)));
    rows.push(plot_pair(
        funnel_chart().with_entry_style(style),
        treemap_chart().with_entry_style(style),
    ));

    // Sankey and Gantt.
    rows.push(Box::new(sankey_chart().with_entry_style(style)));
    rows.push(Box::new(gantt_chart().with_entry_style(style)));
    // Each row rasters (and animates its entry) when shown: mounted as it
    // scrolls into view, one row per frame, so the first visit does not pay
    // for every visible chart in one frame.
    rows.into_iter()
        .map(|row| {
            Box::new(
                Md3Deferred::new(move || row)
                    .with_placeholder_height(DEFAULT_HEIGHT)
                    .with_staggered(true),
            ) as Box<dyn Widget>
        })
        .collect()
}

/// Daily candles of 60 trading sessions (deterministic: a trend with oscillation).
fn candlestick_chart() -> Md3Candlestick {
    const DAY: f64 = 86_400.0;
    let candles: Vec<Candle> = (0..60)
        .map(|i| {
            let f = f64::from(i);
            let base = 100.0 + (f * 0.3).sin() * 5.0 + f * 0.1;
            let close = base + (f64::from(i % 3) - 1.0) * 1.5;
            let high = base.max(close) + 1.0 + f64::from(i % 4) * 0.25;
            let low = base.min(close) - 1.0 - f64::from(i % 5) * 0.25;
            Candle::new(JAN_2026 + f * DAY, base, high, low, close)
        })
        .collect();
    Md3Candlestick::candlestick("ABCD", candles)
        .with_title(tr("Daily quote (60 sessions)"))
        .with_height(280.0)
}

fn funnel_chart() -> Md3Funnel {
    let stages = [
        ("Visits", 12_000.0),
        ("Sign-ups", 4_800.0),
        ("Cart", 2_100.0),
        ("Purchase", 760.0),
    ]
    .iter()
    .map(|(name, value)| ((*name).to_owned(), *value))
    .collect();
    Md3Funnel::funnel(stages)
        .with_title(tr("Sales funnel"))
        .with_height(240.0)
}

fn treemap_chart() -> Md3Treemap {
    let nodes = vec![
        TreemapNode::group(
            "Electronics",
            vec![
                TreemapNode::leaf("Phones", 420.0),
                TreemapNode::leaf("Laptops", 310.0),
            ],
        ),
        TreemapNode::group(
            "Home",
            vec![
                TreemapNode::leaf("Kitchen", 180.0),
                TreemapNode::leaf("Decor", 95.0),
                TreemapNode::leaf("Garden", 60.0),
            ],
        ),
        TreemapNode::group("Books", vec![TreemapNode::leaf("Fiction", 140.0)]),
    ];
    Md3Treemap::treemap(nodes)
        .with_title(tr("Sales by category and product"))
        .with_height(240.0)
}

/// Monthly household budget ($): income that splits into expenses and savings.
fn sankey_chart() -> Md3Sankey {
    let nodes = [
        "Salary",
        "Extra income",
        "Budget",
        "Housing",
        "Groceries",
        "Leisure",
        "Savings",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let links = vec![
        SankeyLink::new(0, 2, 5_000.0),
        SankeyLink::new(1, 2, 800.0),
        SankeyLink::new(2, 3, 2_400.0),
        SankeyLink::new(2, 4, 1_300.0),
        SankeyLink::new(2, 5, 600.0),
        SankeyLink::new(2, 6, 1_500.0),
    ];
    Md3Sankey::sankey(nodes, links).with_title(tr("Monthly household budget"))
}

/// Project of six tasks with progress, a milestone and dependencies.
fn gantt_chart() -> Md3Gantt {
    const DAY: f64 = 86_400.0;
    let tasks = vec![
        GanttTask::new("Survey", JAN_2026, JAN_2026 + 4.0 * DAY)
            .with_progress(1.0)
            .with_color(0),
        GanttTask::new("Design", JAN_2026 + 4.0 * DAY, JAN_2026 + 11.0 * DAY)
            .with_progress(0.6)
            .with_dependencies(vec![0])
            .with_color(1),
        GanttTask::new("Prototype", JAN_2026 + 9.0 * DAY, JAN_2026 + 16.0 * DAY)
            .with_progress(0.3)
            .with_dependencies(vec![1])
            .with_color(2),
        GanttTask::new("Development", JAN_2026 + 11.0 * DAY, JAN_2026 + 24.0 * DAY)
            .with_progress(0.0)
            .with_dependencies(vec![1, 2])
            .with_color(3),
        GanttTask::new("Testing", JAN_2026 + 24.0 * DAY, JAN_2026 + 28.0 * DAY)
            .with_dependencies(vec![3])
            .with_color(4),
        GanttTask::new("Launch", JAN_2026 + 28.0 * DAY, JAN_2026 + 28.0 * DAY)
            .with_dependencies(vec![4])
            .with_color(5),
    ];
    Md3Gantt::gantt(tasks).with_title(tr("Project schedule"))
}

fn histogram_chart() -> Md3Histogram {
    let latencies: Vec<f64> = (0..400)
        .map(|i| 20.0 + f64::from((i * 37) % 113) * 0.8)
        .collect();
    Md3Histogram::histogram("Response time", &latencies)
        .with_title(tr("Response time (ms)"))
        .with_height(240.0)
}

/// Deterministic sample of 30 values around `base`.
fn sample(base: f64, step: u32) -> Vec<f64> {
    (0..30u32)
        .map(|i| base + f64::from((i * step) % 17) * 1.5)
        .collect()
}

fn box_plot_chart() -> Md3BoxPlot {
    Md3BoxPlot::box_plot(vec![
        ("Mon".to_owned(), sample(30.0, 3)),
        ("Tue".to_owned(), sample(34.0, 5)),
        ("Wed".to_owned(), sample(28.0, 7)),
        ("Thu".to_owned(), sample(40.0, 2)),
    ])
    .with_title(tr("Latency per day (ms)"))
    .with_height(240.0)
}

fn weekdays() -> Vec<String> {
    ["Mon", "Tue", "Wed", "Thu", "Fri"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
}

fn heatmap_chart() -> Md3Heatmap {
    let hours: Vec<String> = ["08:00", "10:00", "12:00", "14:00", "16:00", "18:00"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let values: Vec<Vec<f64>> = (0..hours.len())
        .map(|h| {
            (0..5)
                .map(|d| f64::from(((h * 7 + d * 11) % 23) as u32) * 4.0)
                .collect()
        })
        .collect();
    Md3Heatmap::heatmap(weekdays(), hours, values)
        .with_title(tr("Orders by weekday and hour"))
        .with_height(240.0)
}

fn gauge_chart() -> Md3Gauge {
    Md3Gauge::new(
        Gauge::new(tr("CPU usage"), 72.0, 0.0, 100.0)
            .with_unit(" %")
            .with_ranges(vec![
                GaugeRange::new(0.0, 60.0, "Normal"),
                GaugeRange::new(60.0, 85.0, tr("High")),
                GaugeRange::new(85.0, 100.0, tr("Critical")),
            ])
            .with_thresholds(vec![85.0]),
    )
    .with_title(tr("CPU usage"))
    .with_height(240.0)
}

fn radar_chart() -> Md3Radar {
    let axes: Vec<String> = ["Price", "Quality", "Delivery", "Support", "Brand"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    Md3Radar::radar(
        axes,
        vec![
            Series::from_values("Supplier A", &[4.0, 3.0, 5.0, 2.0, 4.0]),
            Series::from_values("Supplier B", &[2.0, 5.0, 3.0, 4.0, 3.0]),
        ],
    )
    .with_title(tr("Supplier evaluation"))
    .with_height(240.0)
}

/// Row of sparklines with a label above each one.
fn sparkline_row(style: EntryStyle) -> Box<dyn Widget> {
    let mut row = wrap_row(24.0);
    let series: [(&str, Vec<f64>); 4] = [
        ("Sales", vec![3.0, 4.5, 4.0, 6.0, 5.5, 7.0, 6.5]),
        ("Visits", vec![30.0, 28.0, 35.0, 33.0, 40.0, 38.0, 45.0]),
        ("Errors", vec![2.0, 1.0, 3.0, 2.0, 1.0, 4.0, 2.0]),
        (
            "Latency",
            vec![120.0, 118.0, 131.0, 127.0, 140.0, 122.0, 119.0],
        ),
    ];
    for (name, values) in series {
        let mut cell = FlexContainer::col();
        cell.style.gap_row = CssValue::Dp(4.0);
        cell.add_child(Label::new(tr(name)));
        cell.add_child(
            Md3Sparkline::sparkline(tr(name), values)
                .with_entry_style(style)
                .with_width(160.0),
        );
        row.add_child(cell);
    }
    Box::new(row)
}

/// Grid with a sparkline column (trend per product).
fn sparkline_grid() -> Md3DataGrid {
    let products = ["Coffee", "Tea", "Cocoa", "Mate"];
    let data: Vec<Vec<CellValue>> = products
        .iter()
        .enumerate()
        .map(|(i, name)| {
            vec![
                CellValue::Text((*name).to_owned()),
                CellValue::Number(f64::from(((i + 1) * 40) as u32)),
            ]
        })
        .collect();
    let columns = vec![
        Column::new("product", tr("Product")).with_sortable(true),
        Column::new("trend", tr("Trend (12 months)"))
            .with_width(ColumnWidth::Fixed(200.0))
            .with_cell(|row| {
                let values: Vec<f64> = (0..12)
                    .map(|m| f64::from(((m + row * 5) % 9) as u32) + 2.0 + f64::from(row as u32))
                    .collect();
                Box::new(
                    Md3Sparkline::sparkline(
                        if is_pt() {
                            format!("Tendência {row}")
                        } else {
                            format!("Trend {row}")
                        },
                        values,
                    )
                    .with_height(24.0),
                )
            }),
        Column::new("total", tr("Total (thousands)")).with_sortable(true),
    ];
    Md3DataGrid::new(
        columns,
        VecRowProvider::new(["product", "trend", "total"], data),
    )
    .with_label(tr("Sales trend per product"))
    .with_height(200.0)
}

/// Page charts.
pub fn build_charts_r9_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(Label::new(
        tr("Charts: md3-charts on the 2D canvas. Focus a chart and use the arrows to walk through the data (hidden table for screen readers); +, - and 0 control the zoom and Shift+arrows move the view."),
    ));

    // Entry picker: writes the chosen index; the chart list (`DynamicView`)
    // is rebuilt with the style when the index changes. Named page state:
    // chosen entry and GPU backend.
    let choice = Signal::named("gallery/charts_r9/entry", 0usize);
    let segments = ENTRY_STYLES
        .iter()
        .map(|(_, label)| SegmentedButtonSegment::new(tr(label)))
        .collect::<Vec<_>>();
    if let Ok(picker) =
        Md3SegmentedButton::new(tr("Chart entry"), segments, SegmentedButtonMode::Single)
    {
        let writer = choice;
        col.add_child(section(
            tr("Entry"),
            "",
            picker
                .with_selected_indices(vec![0])
                .with_on_change(move |selected| {
                    if let Some(index) = selected.first() {
                        writer.set(*index);
                    }
                }),
        ));
    }

    // Draw on the GPU: switch of the global canvas backend. The list key
    // includes the switch, so toggling rebuilds the charts (their cache also
    // depends on the backend) and asks for a new frame.
    let gpu = Signal::named(
        "gallery/charts_r9/gpu",
        canvas_backend() == CanvasBackend::Gpu,
    );
    let mut backend_row = FlexContainer::col();
    backend_row.style.gap_row = CssValue::Dp(4.0);
    backend_row.add_child(Md3Switch::new(gpu).with_label(tr("Draw on GPU")));
    backend_row.add_child(Label::new(
        tr("CPU: rasterized and sent as a texture (also used by the PNG export). GPU: vector scene drawn by the WGSL shaders."),
    ));
    col.add_child(section(tr("Rendering"), "", backend_row));

    let mut charts = DynamicView::new(
        move || (choice.get(), gpu.get()),
        |(index, on_gpu): &(usize, bool)| {
            set_canvas_backend(if *on_gpu {
                CanvasBackend::Gpu
            } else {
                CanvasBackend::Cpu
            });
            chart_rows(entry_style_at(*index))
        },
    );
    charts.style.gap_row = CssValue::Dp(16.0);
    col.add_child(section(tr("Charts"), "", charts));

    Box::new(col)
}

/// Playground series, with name and values; the count comes from the control.
const PLAY_SERIES: [(&str, [f64; 6]); 3] = [
    ("Revenue", [3.0, 5.0, 4.0, 6.0, 5.5, 7.0]),
    ("Cost", [2.0, 3.5, 3.0, 4.5, 4.0, 5.0]),
    ("Profit", [1.0, 1.5, 1.0, 1.5, 1.5, 2.0]),
];

/// Chart playground: type, legend and number of series.
pub fn build_chart_playground() -> Box<dyn Widget> {
    let kind = Signal::new(0usize);
    let legend = Signal::new(true);
    let count = Signal::new(2.0f32);
    let key = move || {
        (
            kind.try_get().unwrap_or(0),
            legend.try_get().unwrap_or(true),
            count.try_get().unwrap_or(2.0).round() as usize,
        )
    };
    Playground::new(key, |&(kind, legend, count)| {
        let series: Vec<Series> = PLAY_SERIES
            .iter()
            .take(count.clamp(1, PLAY_SERIES.len()))
            .map(|(name, values)| Series::from_values(*name, values))
            .collect();
        let chart = match kind {
            1 => Md3Chart::area(series),
            2 => Md3Chart::bar(months(), series),
            _ => Md3Chart::line(series),
        };
        Box::new(
            chart
                .with_title("Playground")
                .with_legend(legend)
                .with_height(260.0),
        )
    })
    .select(tr("Type"), &["Line", "Area", "Bars"].map(tr), kind)
    .switch(tr("Legend"), legend)
    .slider(tr("Series"), 1.0, 3.0, count)
    .code(move || {
        let (kind, legend, count) = key();
        let joined = PLAY_SERIES
            .iter()
            .take(count.clamp(1, PLAY_SERIES.len()))
            .map(|(name, values)| format!("Series::from_values(\"{name}\", &{values:?})"))
            .collect::<Vec<_>>()
            .join(", ");
        let call = match kind {
            1 => format!("area(vec![{joined}])"),
            2 => format!("bar(months, vec![{joined}])"),
            _ => format!("line(vec![{joined}])"),
        };
        format!(
            "let chart = Md3Chart::{call}\n    .with_title(\"Playground\")\n    .with_legend({legend});"
        )
    })
    .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn chart_playground_builds_and_lays_out() {
        let mut root = build_chart_playground();
        let mut frame = Frame::default();
        frame.draw(&mut root);
        assert!(frame.text.iter().any(|t| t.text == "Properties"));
    }

    /// Boxes of the two cells of a pair in a line of `width` dp.
    fn pair_in(width: f32) -> [iron_engine_ui::layout::LayoutRect; 2] {
        let pair = plot_pair(FlexContainer::col(), FlexContainer::col());
        let cells: Vec<_> = pair.children().iter().map(|c| c.id()).collect();
        let mut line = FlexContainer::col();
        line.style.width = CssValue::Dp(width);
        line.add_child_box(pair);
        // The root takes the size of the window; the line keeps its own.
        let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(line));
        let mut frame = Frame::default();
        frame.draw(&mut root);
        [frame.boxes[&cells[0]], frame.boxes[&cells[1]]]
    }

    #[test]
    fn two_charts_share_a_wide_line_and_take_a_narrow_one_whole() {
        // Width of the page column in a window of 1280, 800 and 360 dp.
        let [a, b] = pair_in(756.0);
        assert_eq!((a.width, b.width, b.x - a.x), (370.0, 370.0, 386.0));
        for width in [576.0, 264.0] {
            let [a, b] = pair_in(width);
            assert_eq!((a.width, b.width), (width, width));
            assert_eq!(a.x, b.x, "one under the other");
        }
    }
}
