//! Costs of the `Md3Plot` kinds. Each bound failed on the code before its
//! fix; one measurement each, so the bounds run only with IRON_TIME_BUDGETS
//! (the serial test step).
#![cfg(feature = "charts")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use crate::support;
use crate::support::charts::frame;
use support::*;

use iron_engine_ui::charts::{
    Funnel, Heatmap, Md3Plot, Radar, Sankey, SankeyLink, Series, Sparkline, Treemap,
};
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("k{i}")).collect()
}

fn grid(n: usize) -> Vec<Vec<f64>> {
    (0..n)
        .map(|r| (0..n).map(|c| (r * c) as f64).collect())
        .collect()
}

/// Every cell recomputed the colour range over all values and
/// solved an HCT colour, so a 160 × 160 raster took about 1 s. The range is
/// kept by the spec and the colour comes from a 256-entry table.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn a_160_by_160_heatmap_rasterizes_in_milliseconds() {
    let p = Md3Plot::new(Heatmap::new(names(160), names(160), grid(160)).with_values_shown(false))
        .without_entry_animation();
    let rect = LayoutRect::new(0.0, 0.0, 1600.0, 1200.0);
    let theme = ThemeManager::default();
    let t = Instant::now();
    frame(&p, rect, &theme);
    let first = ms(t);
    let raster = p
        .last_raster()
        .map_or(f64::NAN, |r| r.micros as f64 / 1000.0);
    eprintln!("heatmap 160²: first frame {first:.2} ms, raster {raster:.2} ms");
    if time_budgets() {
        // Before: about 1100 ms; later about 26 ms (the canvas filled each
        // rectangle as a general path), then about 19 ms with the exact
        // per-pixel coverage of an axis-aligned rectangle, then about 11 ms
        // with the opaque rectangle's columns measured once and the cells
        // painted row by row (16 to 17 ms before, which this limit refuses).
        // Of the rest, about 3 ms are the page faults of a new raster of 16 MB.
        assert!(raster < 16.0, "{raster:.2} ms");
    }
}

/// A pointer that changes nothing over a settled 80 × 80
/// heatmap with values rebuilt every label (format, measure, two colour
/// solves) on each paint: about 75 ms a hover.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn an_idle_hover_over_an_80_by_80_heatmap_costs_nothing() {
    let mut p =
        Md3Plot::new(Heatmap::new(names(80), names(80), grid(80))).without_entry_animation();
    let rect = LayoutRect::new(0.0, 0.0, 2400.0, 1600.0);
    let theme = ThemeManager::default();
    let over = DomEvent::new(DomEventKind::PointerMove {
        x: 1200.0,
        y: 800.0,
    });
    p.handle_event(&over, rect);
    frame(&p, rect, &theme);
    let t = Instant::now();
    for _ in 0..20 {
        p.handle_event(&over, rect);
        frame(&p, rect, &theme);
    }
    let each = ms(t) / 20.0;
    eprintln!("heatmap 80² idle hover: {each:.3} ms a paint");
    if time_budgets() {
        // Before: about 75 ms. What is left is the axis labels and the tooltip.
        assert!(each < 5.0, "{each:.3} ms");
    }
}

/// `Sankey::new` ran a depth-first search and allocated a
/// visited vector for every link: a chain of 8000 links given tail first
/// took about 155 ms.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn an_8000_link_sankey_builds_in_linear_time() {
    let n = 8001;
    let links: Vec<SankeyLink> = (0..n - 1)
        .rev()
        .map(|i| SankeyLink::new(i, i + 1, 1.0))
        .collect();
    let t = Instant::now();
    let s = Sankey::new(names(n), links);
    let build = ms(t);
    assert!((0..n - 1).all(|k| s.is_link_drawn(k)));
    eprintln!("sankey 8000-link chain: {build:.2} ms");
    if time_budgets() {
        assert!(build < 10.0, "{build:.2} ms");
    }
}

/// The treemap's layout memo was keyed by the whole rectangle,
/// and the raster draws in local coordinates while the hit test uses screen
/// ones, so during the `Draw` entry each frame squarified 100k leaves twice
/// (about 5 ms each). The memo is keyed by the size now.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn a_hit_after_each_entry_raster_reuses_the_treemap_layout() {
    let t = Treemap::from_values(
        (0..100_000)
            .map(|i| (format!("t{i}"), ((i * 7919) % 1000) as f64 + 1.0))
            .collect(),
    );
    let mut p = Md3Plot::new(t);
    let rect = LayoutRect::new(0.0, 0.0, 1200.0, 800.0);
    let theme = ThemeManager::default();
    let mut hits = 0.0;
    for _ in 0..10 {
        frame(&p, rect, &theme);
        let t = Instant::now();
        std::hint::black_box(p.hit(rect, 600.0, 400.0));
        hits += ms(t);
        p.tick(FRAME);
    }
    eprintln!("treemap 100k: 10 hits after entry rasters {hits:.2} ms");
    if time_budgets() {
        assert!(hits < 2.0, "{hits:.2} ms");
    }
}

/// The sparkline's extent was folded over every value on each
/// anchor (3 per paint, 21 per accessibility snapshot).
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn a_million_point_sparkline_anchors_without_scanning() {
    let v: Vec<f64> = (0..1_000_000).map(|i| (i as f64 * 0.001).sin()).collect();
    let p = Md3Plot::new(Sparkline::new("s", v));
    let rect = LayoutRect::new(0.0, 0.0, 400.0, 32.0);
    let _ = p.anchor(rect, 0, 0);
    let t = Instant::now();
    for i in 0..100 {
        std::hint::black_box(p.anchor(rect, i * 9_999, 0));
    }
    let anchors = ms(t);
    eprintln!("sparkline 1M: 100 anchors {anchors:.3} ms");
    if time_budgets() {
        assert!(anchors < 1.0, "{anchors:.3} ms");
    }
}

/// Each funnel bar folded the maximum of every stage (twice per
/// stage in the drawing, once in the labels): quadratic, 20,000 stages took
/// about 4 s for the first frame. What is left is drawing 40,000 shapes.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn a_20000_stage_funnel_rasterizes_in_linear_time() {
    let first = |n: usize| {
        let stages: Vec<(String, f64)> = (0..n)
            .map(|i| (format!("e{i}"), n as f64 - i as f64))
            .collect();
        let p = Md3Plot::new(Funnel::new(stages)).without_entry_animation();
        let rect = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
        let t = Instant::now();
        frame(&p, rect, &ThemeManager::default());
        ms(t)
    };
    let (half, full) = (first(10_000), first(20_000));
    let ratio = full / half;
    eprintln!("funnel: first frame 10k {half:.2} ms, 20k {full:.2} ms (× {ratio:.2})");
    if time_budgets() {
        // Before: about 4 s at 20k, × 4 (quadratic).
        assert!(full < 400.0 && ratio < 3.0, "{full:.2} ms, × {ratio:.2}");
    }
}

/// Each radar vertex folded the extent of every point, and the
/// hit test computes every anchor: quadratic in the points per pointer move.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn a_radar_hit_is_linear_in_the_points() {
    let axes = 200;
    let series: Vec<Series> = (0..20)
        .map(|s| {
            let v: Vec<f64> = (0..axes).map(|i| ((i * 7 + s * 13) % 50) as f64).collect();
            Series::from_values(format!("s{s}"), &v)
        })
        .collect();
    let p = Md3Plot::new(Radar::new(names(axes), series));
    let rect = LayoutRect::new(0.0, 0.0, 800.0, 800.0);
    let _ = p.hit(rect, 400.0, 300.0);
    let t = Instant::now();
    for i in 0..10 {
        std::hint::black_box(p.hit(rect, 300.0 + i as f32 * 10.0, 300.0));
    }
    let hits = ms(t);
    eprintln!("radar 200 × 20: 10 hits {hits:.2} ms");
    if time_budgets() {
        assert!(hits < 2.0, "{hits:.2} ms");
    }
}
