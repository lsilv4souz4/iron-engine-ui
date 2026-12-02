//! Costs of the chart widgets. Each bound failed on the code before its
//! fix; one measurement each, so the bounds run only with IRON_TIME_BUDGETS
//! (the serial test step).
#![cfg(feature = "charts")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use crate::support;
use support::*;

use iron_engine_ui::charts::{Md3Chart, Series};
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// With 1 million points, the geometry's cache key and every
/// hit test scanned all of them for the extents (about 3.5 ms a call, three
/// calls or more a frame). The extents are now kept per data revision.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn a_million_points_are_not_scanned_on_every_geometry_or_hit() {
    let pts: Vec<(f64, f64)> = (0..1_000_000)
        .map(|i| (i as f64, (i as f64 * 0.001).sin()))
        .collect();
    let c = Md3Chart::line(vec![Series::new("s", pts)]);
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 400.0);
    let _ = c.geometry(rect);
    // Once per revision: the series' x order, about 1 ms.
    let _ = c.hit(rect, 400.0, 200.0);
    let t = Instant::now();
    for _ in 0..10 {
        let _ = c.geometry(rect);
    }
    let geometry = ms(t);
    let t = Instant::now();
    for _ in 0..10 {
        let _ = c.hit(rect, 400.0, 200.0);
    }
    let hit = ms(t);
    eprintln!("1M points: 10 geometries {geometry:.2} ms, 10 hits {hit:.2} ms");
    if time_budgets() {
        // Before: 35 ms and 34 ms.
        assert!(geometry < 2.0 && hit < 2.0, "{geometry:.2} / {hit:.2} ms");
    }
}

/// Each bubble's radius refolded the maximum of every size, so
/// a hit test over 20,000 bubbles was quadratic (about 630 ms, against
/// 0.2 ms for a plain scatter).
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn a_hit_over_twenty_thousand_bubbles_is_linear() {
    let n = 20_000;
    let pts: Vec<(f64, f64)> = (0..n).map(|i| (i as f64, (i % 97) as f64)).collect();
    let sizes = vec![(0..n).map(|i| (i % 13) as f64 + 1.0).collect::<Vec<_>>()];
    let c = Md3Chart::bubble(vec![Series::new("s", pts)], sizes);
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 400.0);
    let _ = c.hit(rect, 400.0, 200.0);
    let t = Instant::now();
    let _ = c.hit(rect, 400.0, 200.0);
    let hit = ms(t);
    eprintln!("20k bubbles: hit {hit:.2} ms");
    if time_budgets() {
        assert!(hit < 5.0, "{hit:.2} ms");
    }
}

/// Each slice summed the slices before it, so a hit test over
/// 5,000 slices was quadratic (about 9.4 ms).
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn a_hit_over_five_thousand_slices_is_a_search() {
    let values: Vec<f64> = (0..5000).map(|i| (i % 7) as f64 + 1.0).collect();
    let labels: Vec<String> = (0..5000).map(|i| format!("l{i}")).collect();
    let c = Md3Chart::pie(labels, &values);
    let rect = LayoutRect::new(0.0, 0.0, 400.0, 400.0);
    let _ = c.hit(rect, 300.0, 250.0);
    let t = Instant::now();
    for _ in 0..10 {
        let _ = c.hit(rect, 300.0, 250.0);
    }
    let hit = ms(t);
    eprintln!("5,000 slices: 10 hits {hit:.3} ms");
    if time_budgets() {
        assert!(hit < 1.0, "{hit:.3} ms");
    }
}

/// The geometry of a bar chart of 100,000 categories shaped
/// every label to find the widest one, and kept 12,500 overlapping labels
/// (a step of at least 1 dp). Only the kept labels are made now, and they
/// do not overlap.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn a_hundred_thousand_categories_make_only_the_labels_kept() {
    let n = 100_000;
    let cats: Vec<String> = (0..n).map(|i| format!("cat{i}")).collect();
    let values: Vec<f64> = (0..n).map(|i| (i % 17) as f64).collect();
    let c = Md3Chart::bar(cats, vec![Series::from_values("v", &values)]);
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 400.0);
    let t = Instant::now();
    let g = c.geometry(rect);
    let geometry = ms(t);
    let labels = g.x_ticks.len();
    let closest = g
        .x_ticks
        .windows(2)
        .map(|w| (w[1].0 - w[0].0).abs())
        .fold(f32::MAX, f32::min);
    eprintln!(
        "100k categories: geometry {geometry:.1} ms, {labels} labels, closest {closest:.1} dp"
    );
    assert!(labels <= 40, "{labels} labels on 800 dp");
    assert!(closest >= 20.0, "labels {closest:.1} dp apart");
    if time_budgets() {
        assert!(geometry < 30.0, "{geometry:.1} ms");
    }
}

/// A scatter of 1 million points drew a circle per point, and a
/// pointer move read every point. Above about one point per square dp the
/// points are drawn per 1 dp cell, and the hit test asks a 2-d tree built
/// once per revision.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn a_scatter_of_a_million_points_is_drawn_by_cell_and_hit_by_tree() {
    use crate::support::charts::frame;
    use iron_engine_ui::core::theme::ThemeManager;
    let pts: Vec<(f64, f64)> = (0..1_000_000)
        .map(|i| {
            let t = i as f64;
            ((t * 0.618).fract() * 100.0, (t * 0.414).fract() * 50.0)
        })
        .collect();
    let c = Md3Chart::scatter(vec![Series::new("s", pts)]).without_entry_animation();
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 400.0);
    let theme = ThemeManager::default();
    let t = Instant::now();
    frame(&c, rect, &theme);
    let draw = ms(t);
    let t = Instant::now();
    let _ = c.hit(rect, 400.0, 200.0);
    let scan = ms(t);
    let t = Instant::now();
    let _ = c.hit(rect, 400.0, 200.0);
    let build = ms(t);
    let t = Instant::now();
    for k in 0..100 {
        let _ = c.hit(rect, 100.0 + k as f32 * 6.0, 200.0);
    }
    let hits = ms(t);
    eprintln!(
        "1M scatter: first frame {draw:.0} ms, first hit (scan) {scan:.1} ms, second (tree) {build:.0} ms, 100 hits {hits:.2} ms"
    );
    if time_budgets() {
        assert!(draw < 400.0 && hits < 5.0, "{draw:.0} ms / {hits:.2} ms");
        // The hit that builds the index stays inside a frame (the 2-d tree
        // sorted every point: about 43 ms; the grid about 13 ms).
        assert!(build < 16.0, "index build {build:.1} ms");
    }
}

/// Horizontal bars of 100,000 categories made and shaped every
/// category's label, and kept a label per band however thin (overlapping).
/// The widest label comes from a sample and only the kept labels are made.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn a_hundred_thousand_horizontal_bars_make_only_the_labels_kept() {
    use iron_engine_ui::charts::Orientation;
    let n = 100_000;
    let cats: Vec<String> = (0..n).map(|i| format!("cat{i}")).collect();
    let values: Vec<f64> = (0..n).map(|i| (i % 17) as f64).collect();
    let c = Md3Chart::bar(cats, vec![Series::from_values("v", &values)])
        .with_orientation(Orientation::Horizontal);
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 400.0);
    let t = Instant::now();
    let g = c.geometry(rect);
    let geometry = ms(t);
    let labels = g.y_ticks.len();
    eprintln!("100k horizontal bars: geometry {geometry:.1} ms, {labels} labels");
    assert!(labels <= 40, "{labels} labels on 400 dp");
    if time_budgets() {
        assert!(geometry < 30.0, "{geometry:.1} ms");
    }
}
