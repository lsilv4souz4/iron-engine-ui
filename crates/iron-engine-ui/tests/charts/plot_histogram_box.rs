//! Types of the `Md3Plot` frame (histogram, box plot, sparkline,
//! gauge, heat map and radar). Each type announces its own summary,
//! navigates by keyboard, shows the tooltip on receiving focus, exports CSV with the
//! same table as accessibility, settles the entry without idle work and
//! handles large data. There are also checks specific to each type.
#![cfg(feature = "charts")]

use crate::support;
use crate::support::charts::check;
use crate::support::charts::frame;
use crate::support::charts::settle_and_idle;
use crate::support::charts::some;
use support::*;

use iron_engine_ui::charts::{
    EntryStyle, Gauge, GaugeRange, Histogram, Md3BoxPlot, Md3Gauge, Md3Heatmap, Md3Histogram,
    Md3Plot, Md3Radar, Md3Sparkline, PlotSpec, Series,
};
use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};

type R = Result<(), String>;

fn hist_values() -> Vec<f64> {
    (0..500).map(|i| f64::from((i * 37) % 101) / 10.0).collect()
}

fn box_groups() -> Vec<(String, Vec<f64>)> {
    vec![
        ("North".into(), (1..=9).map(f64::from).collect()),
        (
            "South".into(),
            (1..=9).map(|i| f64::from(i) * 1.5).collect(),
        ),
    ]
}

fn spark_values() -> Vec<f64> {
    vec![3.0, 4.5, 4.0, 6.0, 5.5, 7.0, 6.5]
}

fn heat_cols() -> Vec<String> {
    vec!["Mon".into(), "Tue".into(), "Wed".into()]
}

fn heat_rows() -> Vec<String> {
    vec!["08h".into(), "09h".into()]
}

fn heat_values() -> Vec<Vec<f64>> {
    vec![vec![1.0, 4.0, 3.0], vec![2.0, 5.0, 6.0]]
}

fn radar_axes() -> Vec<String> {
    ["Price", "Quality", "Delivery", "Support", "Brand"]
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

fn radar_series() -> Vec<Series> {
    vec![
        Series::from_values("Supplier A", &[4.0, 3.0, 5.0, 2.0, 4.0]),
        Series::from_values("Supplier B", &[2.0, 5.0, 3.0, 4.0, 3.0]),
    ]
}

/// Checks common to every type of the frame.
fn check_kind<S: PlotSpec + 'static>(name: &str, prefix: &str, make: impl Fn() -> Md3Plot<S>) -> R {
    // Summary, navigation and tooltip.
    let mut c = make().without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    check(
        c.summary().starts_with(prefix),
        format!("{name}: summary {}", c.summary()),
    )?;
    c.handle_event(&key(RIGHT), rect);
    check(
        c.active().is_some(),
        format!("{name}: ArrowRight without an active item"),
    )?;
    check(
        c.active_text().is_some(),
        format!("{name}: active item without text"),
    )?;
    let first = c.active();
    c.handle_event(&key(END), rect);
    check(
        c.active().is_some(),
        format!("{name}: End without an active item"),
    )?;
    if c.spec().dims().0 > 1 {
        check(
            c.active() != first,
            format!("{name}: End did not change the active item"),
        )?;
    }

    // Tooltip after focus: more texts than with no active item.
    let mut plain = make().without_entry_animation();
    let rect_p = std_layout(&mut plain, 500.0)?;
    let (_, plain_text) = paint(&plain, rect_p);
    let mut focused = make().without_entry_animation();
    let rect_f = std_layout(&mut focused, 500.0)?;
    focused.handle_event(&DomEvent::new(DomEventKind::Focus), rect_f);
    check(
        focused.active().is_some(),
        format!("{name}: focus did not activate an item"),
    )?;
    let (_, focused_text) = paint(&focused, rect_f);
    check(
        focused_text.len() > plain_text.len(),
        format!(
            "{name}: tooltip missing ({} texts with focus, {} without)",
            focused_text.len(),
            plain_text.len()
        ),
    )?;

    // CSV: header and one line per table row.
    let csv = c.export_csv();
    let header = some(csv.lines().next(), "empty CSV")?;
    check(!header.is_empty(), format!("{name}: CSV header empty"))?;
    let rows = c.data_table().rows.len();
    check(
        csv.lines().count() == rows + 1,
        format!(
            "{name}: CSV with {} lines, expected {}",
            csv.lines().count(),
            rows + 1
        ),
    )?;

    // Accessibility: table and cells.
    let q = A11yQuery::of_widget(&c, rect);
    check(
        !q.by_role(AccessibilityRole::Table).is_empty(),
        format!("{name}: no table node"),
    )?;
    check(
        !q.by_role(AccessibilityRole::Cell).is_empty(),
        format!("{name}: no cell nodes"),
    )?;
    q.assert_tree_valid()
        .map_err(|e| format!("{name}: invalid tree: {e}"))?;

    // The entry settles and then goes idle.
    let mut animated = make();
    let rect_a = std_layout(&mut animated, 500.0)?;
    settle_and_idle(name, &mut animated, rect_a)?;

    // Fade entry: at most two rasterizations.
    let mut fade = make().with_entry_style(EntryStyle::Fade);
    let rect_fade = std_layout(&mut fade, 500.0)?;
    let theme = ThemeManager::default();
    let mut frames = 0;
    loop {
        frame(&fade, rect_fade, &theme);
        if !fade.tick(FRAME) {
            break;
        }
        frames += 1;
        check(frames < 600, format!("{name}: Fade does not settle"))?;
    }
    check(
        fade.rasters_built() <= 2,
        format!("{name}: Fade rasterized {} times", fade.rasters_built()),
    )
}

#[test]
fn histogram_common_contract() -> R {
    check_kind("histogram", "Histogram", || {
        Md3Histogram::histogram("Latency", &hist_values())
    })
}

#[test]
fn boxplot_common_contract() -> R {
    check_kind(
        "box plot",
        "Box plot",
        || Md3BoxPlot::box_plot(box_groups()),
    )
}

#[test]
fn sparkline_common_contract() -> R {
    check_kind("sparkline", "Sparkline", || {
        Md3Sparkline::sparkline("Sales", spark_values())
    })
}

#[test]
fn gauge_common_contract() -> R {
    check_kind("gauge", "Gauge", || {
        Md3Gauge::new(
            Gauge::new("Load", 62.0, 0.0, 100.0)
                .with_unit(" %")
                .with_ranges(vec![
                    GaugeRange::new(0.0, 60.0, "Normal"),
                    GaugeRange::new(60.0, 90.0, "Warning"),
                    GaugeRange::new(90.0, 100.0, "Critical"),
                ])
                .with_thresholds(vec![90.0]),
        )
    })
}

#[test]
fn heatmap_common_contract() -> R {
    check_kind("heat map", "Heatmap", || {
        Md3Heatmap::heatmap(heat_cols(), heat_rows(), heat_values())
    })
}

#[test]
fn radar_common_contract() -> R {
    check_kind("radar", "Radar chart", || {
        Md3Radar::radar(radar_axes(), radar_series())
    })
}

#[test]
fn histogram_counts_sum_to_input_size() -> R {
    let values = hist_values();
    let h = Md3Histogram::histogram("Latency", &values);
    let spec: &Histogram = h.spec();
    let total: usize = spec.bins().iter().map(|b| b.count).sum();
    check(
        total == values.len(),
        format!("sum of the bins {total} != {}", values.len()),
    )?;
    check(
        spec.total() == values.len(),
        format!("total {} != {}", spec.total(), values.len()),
    )
}

#[test]
fn boxplot_median_and_outlier_of_1_to_9_and_100() -> R {
    let mut values: Vec<f64> = (1..=9).map(f64::from).collect();
    values.push(100.0);
    let b = Md3BoxPlot::box_plot(vec![("Group".into(), values)]);
    let (_, stats) = some(b.spec().groups().first(), "no group")?;
    check(
        (stats.median - 5.5).abs() < 1e-9,
        format!("median {}", stats.median),
    )?;
    check(
        stats.outliers.len() == 1,
        format!("outliers {:?}", stats.outliers),
    )
}

#[test]
fn gauge_value_outside_range_is_clamped_and_anchored() -> R {
    let theme = ThemeManager::default();
    for value in [-50.0, 130.0, f64::NAN] {
        let mut g = Md3Gauge::gauge("Pressure", value, 0.0, 100.0).without_entry_animation();
        let rect = std_layout(&mut g, 400.0)?;
        let _ = frame(&g, rect, &theme);
        let anchor = some(g.anchor(rect, 0, 0), "needle without anchor")?;
        check(
            anchor.0.is_finite() && anchor.1.is_finite(),
            format!("anchor not finite for {value}"),
        )?;
        check(
            anchor.0 >= rect.x - 1.0 && anchor.0 <= rect.x + rect.width + 1.0,
            format!("anchor outside the frame for {value}: {anchor:?}"),
        )?;
    }
    Ok(())
}

#[test]
fn heatmap_nan_cell_reads_no_data() -> R {
    // values[row][column]: row 0 and column 1 ("Tue" at 08h) have no data.
    let mut values = heat_values();
    values[0][1] = f64::NAN;
    let mut h = Md3Heatmap::heatmap(heat_cols(), heat_rows(), values).without_entry_animation();
    std_layout(&mut h, 500.0)?;
    // Item (r, c) = (column, row).
    h.set_active(Some((1, 0)));
    let text = some(h.active_text(), "NaN without text")?;
    check(text.contains("no data"), format!("NaN text: {text}"))
}

#[test]
fn radar_spin_entry_rasterizes_at_most_twice() -> R {
    let mut c = Md3Radar::radar(radar_axes(), radar_series()).with_entry_style(EntryStyle::Spin);
    let rect = std_layout(&mut c, 400.0)?;
    let theme = ThemeManager::default();
    let mut frames = 0;
    loop {
        frame(&c, rect, &theme);
        if !c.tick(FRAME) {
            break;
        }
        frames += 1;
        check(frames < 600, "radar: spin does not settle")?;
    }
    check(
        c.rasters_built() <= 2,
        format!("radar with spin rasterized {} times", c.rasters_built()),
    )
}

/// The wall-clock budget runs only with `IRON_TIME_BUDGETS` set; by default the test asserts the work.
#[test]
fn large_data_renders_one_settled_frame_within_budget() -> R {
    let theme = ThemeManager::default();
    let big: Vec<f64> = (0..10_000)
        .map(|i| (f64::from(i) * 0.01).sin() + 2.0)
        .collect();

    let mut hist = Md3Histogram::histogram("Large", &big).without_entry_animation();
    let rect = std_layout(&mut hist, 500.0)?;
    frame(&hist, rect, &theme);
    check(
        hist.spec().total() == big.len(),
        "histogram of 10,000 values lost entries",
    )?;

    let mut spark = Md3Sparkline::sparkline("Large", big).without_entry_animation();
    let rect = std_layout(&mut spark, 500.0)?;
    frame(&spark, rect, &theme);
    let info = some(spark.last_raster(), "sparkline without rasterization")?;
    check(info.points > 0, "sparkline: no point rasterized")?;
    if !cfg!(debug_assertions) && time_budgets() {
        check(
            info.micros < 16_000,
            format!("sparkline: {} µs", info.micros),
        )?;
    }
    Ok(())
}
