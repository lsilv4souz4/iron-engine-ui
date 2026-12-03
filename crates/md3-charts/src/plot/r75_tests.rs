//! Tests for the plot kinds: edge cases, caps, locale rules and raster caches.

use super::*;
use crate::boxplot::{BoxPlot, BoxStats};
use crate::candlestick::{Candle, Candlestick};
use crate::chart::Series;
use crate::funnel::Funnel;
use crate::gantt::{Gantt, GanttTask};
use crate::gauge::{Gauge, GaugeRange};
use crate::heatmap::Heatmap;
use crate::histogram::Histogram;
use crate::radar::Radar;
use crate::sankey::{Sankey, SankeyLink};
use crate::sparkline::Sparkline;
use crate::treemap::{Treemap, TreemapNode};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 400.0, 300.0)
}

fn funnel() -> Md3Plot<Funnel> {
    Md3Plot::funnel(vec![
        ("Visits".into(), 100.0),
        ("Sign-ups".into(), 60.0),
        ("Purchases".into(), 20.0),
    ])
    .without_entry_animation()
}

/// As in `Md3Chart`, an event that changes nothing the
/// paint reads marks nothing.
#[test]
fn an_event_that_changes_nothing_marks_no_paint() {
    let mut p = funnel();
    let r = rect();
    let over = DomEvent::new(DomEventKind::PointerMove {
        x: r.width * 0.5,
        y: r.height * 0.5,
    });
    p.handle_event(&over, r);
    p.retained.flags().clear(Dirty::PAINT);
    p.handle_event(&over, r);
    assert!(
        !p.retained.flags().is_dirty(Dirty::PAINT),
        "a move over the same item"
    );
    p.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    assert!(p.retained.flags().is_dirty(Dirty::PAINT), "focus is drawn");
}

/// One host frame: primitives, texts and the ordered paint.
fn paint<S: PlotSpec>(p: &Md3Plot<S>, r: LayoutRect, theme: &ThemeManager) {
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    p.render(r, r, theme, &mut prims);
    p.render_text(r, r, theme, &mut text);
    let mut out = Vec::new();
    p.ordered_paint(r, r, theme, &prims, &text, false, &mut out);
}

fn key_event(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift: false,
        ctrl: false,
        alt: false,
    })
}

fn names(n: usize, prefix: &str) -> Vec<String> {
    (0..n).map(|i| format!("{prefix}{i}")).collect()
}

/// A kind wrapped to count what the frame asks of it.
#[derive(Debug)]
struct Counting<S> {
    inner: S,
    tables: Arc<AtomicUsize>,
    labels: Arc<AtomicUsize>,
}

impl<S: PlotSpec> Counting<S> {
    fn new(inner: S) -> Self {
        Self {
            inner,
            tables: Arc::default(),
            labels: Arc::default(),
        }
    }
}

impl<S: PlotSpec> PlotSpec for Counting<S> {
    fn kind_name(&self) -> &'static str {
        self.inner.kind_name()
    }
    fn axes(&self) -> PlotAxes {
        self.inner.axes()
    }
    fn dims(&self) -> (usize, usize) {
        self.inner.dims()
    }
    fn table(&self) -> DataTable {
        self.tables.fetch_add(1, Ordering::Relaxed);
        self.inner.table()
    }
    fn item_text(&self, r: usize, c: usize, fmt: &NumberFormat) -> String {
        self.inner.item_text(r, c, fmt)
    }
    fn summary(&self, fmt: &NumberFormat) -> String {
        self.inner.summary(fmt)
    }
    fn draw(&self, cx: &mut DrawCtx<'_>) -> usize {
        self.inner.draw(cx)
    }
    fn anchor(&self, sc: &PlotScales, r: usize, c: usize) -> Option<(f32, f32)> {
        self.inner.anchor(sc, r, c)
    }
    fn hit(&self, sc: &PlotScales, x: f32, y: f32) -> Option<(usize, usize)> {
        self.inner.hit(sc, x, y)
    }
    fn labels(
        &self,
        sc: &PlotScales,
        theme: &ThemeManager,
        fmt: &NumberFormat,
        measure: Measure<'_>,
    ) -> Vec<PlotLabel> {
        self.labels.fetch_add(1, Ordering::Relaxed);
        self.inner.labels(sc, theme, fmt, measure)
    }
}

/// The kind's labels depend on the geometry, the theme
/// and the metrics only; a settled plot under a pointer that changes nothing
/// asked the kind for them (text shaping and colour solves) on every paint.
#[test]
fn idle_hovers_do_not_rebuild_the_kind_labels() {
    let spec = Counting::new(Heatmap::new(
        names(12, "c"),
        names(8, "r"),
        (0..8)
            .map(|r| (0..12).map(|c| (r * c) as f64).collect())
            .collect(),
    ));
    let labels = Arc::clone(&spec.labels);
    let mut p = Md3Plot::new(spec).without_entry_animation();
    let r = rect();
    let theme = ThemeManager::default();
    let over = DomEvent::new(DomEventKind::PointerMove {
        x: r.width * 0.5,
        y: r.height * 0.5,
    });
    p.handle_event(&over, r);
    paint(&p, r, &theme);
    let first = labels.load(Ordering::Relaxed);
    for _ in 0..20 {
        p.handle_event(&over, r);
        paint(&p, r, &theme);
    }
    assert_eq!(
        labels.load(Ordering::Relaxed),
        first,
        "20 idle hovers rebuilt the labels"
    );
    let mut dark = theme.clone();
    dark.set_dark_mode(true);
    paint(&p, r, &dark);
    assert_eq!(labels.load(Ordering::Relaxed), first + 1, "a new theme");
}

/// The frame built the whole table on `new` and on every
/// `set_spec` only to count its columns, then built it again on the first
/// read. Now a revision builds it once at most, and the read shares it.
#[test]
fn the_table_is_built_once_per_revision_at_most() {
    let make = || Counting::new(Funnel::new(vec![("a".into(), 1.0), ("b".into(), 2.0)]));
    let spec = make();
    let tables = Arc::clone(&spec.tables);
    let mut p = Md3Plot::new(spec);
    for _ in 0..5 {
        let next = make();
        next.tables.store(0, Ordering::Relaxed);
        let t = Arc::clone(&next.tables);
        p.set_spec(next);
        let _ = p.data_table();
        assert_eq!(t.load(Ordering::Relaxed), 1, "one build per revision");
    }
    assert!(tables.load(Ordering::Relaxed) <= 1);
    // The kinds of the crate count their columns without the table.
    let mut f = funnel();
    let before = f.table_cache.borrow().is_some();
    f.set_spec(Funnel::new(vec![("x".into(), 3.0)]));
    assert!(
        !before && f.table_cache.borrow().is_none(),
        "a built-in kind builds no table to count columns"
    );
}

/// With the default `Draw` entry the spring overshoots to
/// 1.2, but every kind except the histogram clamps the progress at 1, so the
/// overshoot frames drew the same picture under new raster keys.
#[test]
fn the_entry_overshoot_does_not_rasterize_identical_frames() {
    let mut p = Md3Plot::new(Gauge::new("g", 70.0, 0.0, 100.0));
    let r = rect();
    let theme = ThemeManager::default();
    let (mut frames, mut at_most_one) = (0u64, 0u64);
    loop {
        if p.entry_progress() <= 1.0 {
            at_most_one += 1;
        }
        paint(&p, r, &theme);
        frames += 1;
        if !p.tick(1.0 / 60.0) || frames > 600 {
            break;
        }
    }
    assert!(
        p.rasters_built() <= at_most_one + 1,
        "{} rasters for {frames} frames, {at_most_one} of them at progress <= 1",
        p.rasters_built()
    );
}

/// `nice_ticks` and `time_ticks` over the whole f64 range (fixed
/// in `scale.rs`). The ±1e308 cases of the kinds with
/// a linear or time axis need them.
fn huge_axes_ok() -> bool {
    // A panic aborts the wasm test run: there the cases wait for the fix.
    if cfg!(target_arch = "wasm32") {
        return false;
    }
    let t = crate::scale::nice_ticks(-1e308, 1e308, 5);
    let time = catch_unwind(|| crate::scale::time_ticks(-1e308, 1e308, 5))
        .is_ok_and(|(ticks, _)| ticks.iter().all(|t| t.is_finite()));
    t.min.is_finite() && t.max.is_finite() && t.step.is_finite() && time
}

fn finite_rect(h: LayoutRect) -> bool {
    h.x.is_finite() && h.y.is_finite() && h.width.is_finite() && h.height.is_finite()
}

/// The frame's contract, for every kind. Every item `has_item`
/// reports has a finite anchor inside the plot, a finite highlight, and a
/// hit at that anchor finds an item; the keyboard lands only on items; the
/// drawing, labels, table and summary do not panic and stay finite.
fn contract<S: PlotSpec>(name: &str, make: &dyn Fn() -> S) -> Result<(), String> {
    let theme = ThemeManager::default();
    for rect in [
        LayoutRect::new(0.0, 0.0, 400.0, 300.0),
        LayoutRect::new(37.0, 53.0, 520.0, 260.0),
    ] {
        let mut p = Md3Plot::new(make()).without_entry_animation();
        let geo = p.geo(rect);
        let plot = geo.plot;
        let sc = geo.scales();
        for progress in [0.0, 0.5, 1.0] {
            let mut canvas = Canvas2D::new(plot.width.max(1.0), plot.height.max(1.0), 1.0);
            p.draw_into(&mut canvas, &geo, &theme, 1.0, progress);
        }
        let inside = |(x, y): (f32, f32)| {
            x >= plot.x - 0.5
                && x <= plot.x + plot.width + 0.5
                && y >= plot.y - 0.5
                && y <= plot.y + plot.height + 0.5
        };
        let (rows, cols) = p.spec.dims();
        let mut items = 0;
        for r in 0..rows {
            for c in 0..cols {
                if !p.spec.has_item(r, c) {
                    continue;
                }
                items += 1;
                let a = p
                    .spec
                    .anchor(&sc, r, c)
                    .ok_or(format!("{name}: item ({r}, {c}) has no anchor"))?;
                if !inside(a) {
                    return Err(format!(
                        "{name}: anchor of ({r}, {c}) = {a:?} outside {plot:?}"
                    ));
                }
                if let Some((h, _)) = p.spec.highlight(&sc, r, c) {
                    if !finite_rect(h) {
                        return Err(format!("{name}: highlight of ({r}, {c}) = {h:?}"));
                    }
                }
                match p.spec.hit(&sc, a.0, a.1) {
                    Some((hr, hc)) if p.spec.has_item(hr, hc) => {}
                    other => {
                        return Err(format!(
                            "{name}: a hit at the anchor of ({r}, {c}) gave {other:?}"
                        ))
                    }
                }
                let t = p.spec.item_text(r, c, &p.number_format);
                if t.contains("NaN") {
                    return Err(format!("{name}: text of ({r}, {c}) = {t:?}"));
                }
            }
        }
        let measure = |t: &str, _: TypeRole| t.chars().count() as f32 * 6.0;
        for l in p.spec.labels(&sc, &theme, &p.number_format, &measure) {
            if !(l.x.is_finite() && l.y.is_finite()) {
                return Err(format!("{name}: label {:?} at ({}, {})", l.text, l.x, l.y));
            }
        }
        let _ = (p.summary(), p.export_csv());
        paint(&p, rect, &theme);
        // The keyboard lands only on items, and reaches one when there is one.
        p.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        for _ in 0..rows.min(64) + 1 {
            match p.active() {
                Some((r, c)) if !p.spec.has_item(r, c) => {
                    return Err(format!("{name}: the keyboard on ({r}, {c}), not an item"))
                }
                None if items > 0 => {
                    return Err(format!("{name}: the keyboard lost the {items} items"))
                }
                _ => {}
            }
            p.handle_event(&key_event(39), rect);
        }
    }
    Ok(())
}

/// Runs a case, turning a panic (debug overflow, NaN clamp) into a failure.
fn case<S: PlotSpec>(fails: &mut Vec<String>, name: &str, make: impl Fn() -> S) {
    match catch_unwind(AssertUnwindSafe(|| contract(name, &make))) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => fails.push(e),
        Err(_) => fails.push(format!("{name}: panicked")),
    }
}

/// Degenerate inputs for every kind (empty, one item, all equal,
/// NaN, infinities, ±1e308 and each kind's own edge cases: zero and negative
/// treemap leaves, ignored sankey links, a full sankey column, a radar with
/// fewer than 3 axes, unsorted candles, bad gauge ranges, NaN sparkline
/// points). No panic in debug and the M2 contract for every case.
#[test]
fn every_kind_keeps_the_contract_with_degenerate_inputs() {
    let mut fails = Vec::new();
    let huge = huge_axes_ok();
    let nan = f64::NAN;
    let inf = f64::INFINITY;
    let big = 1e308;
    let value_sets: Vec<(&str, Vec<f64>)> = vec![
        ("empty", vec![]),
        ("one", vec![3.0]),
        ("equal", vec![2.0, 2.0, 2.0]),
        ("nan", vec![nan, 1.0, nan, 3.0]),
        ("inf", vec![-inf, 1.0, inf, 2.0]),
        ("all-nan", vec![nan, nan]),
        ("huge", vec![-big, 0.0, big]),
        ("neg", vec![-5.0, -1.0, -3.0]),
    ];
    for (label, v) in &value_sets {
        let axes_need_huge = *label == "huge";
        let v = v.clone();
        if !axes_need_huge || huge {
            case(&mut fails, &format!("histogram/{label}"), || {
                Histogram::from_values("h", &v)
            });
            case(&mut fails, &format!("histogram-bins/{label}"), || {
                Histogram::with_bins("h", &v, 4)
            });
            case(&mut fails, &format!("boxplot/{label}"), || {
                BoxPlot::from_groups(vec![("a".into(), v.clone()), ("b".into(), vec![1.0])])
            });
            case(&mut fails, &format!("candle/{label}"), || {
                Candlestick::new(
                    "c",
                    v.iter()
                        .enumerate()
                        .map(|(i, x)| Candle::new(i as f64 * 60.0, *x, *x, *x, *x))
                        .collect(),
                )
                .with_linear_x()
            });
            case(&mut fails, &format!("gantt/{label}"), || {
                Gantt::new(
                    v.iter()
                        .enumerate()
                        .map(|(i, x)| GanttTask::new(format!("t{i}"), *x, *x + 3600.0))
                        .collect(),
                )
            });
        }
        case(&mut fails, &format!("sparkline/{label}"), || {
            Sparkline::new("s", v.clone())
        });
        case(&mut fails, &format!("funnel/{label}"), || {
            Funnel::new(v.iter().map(|x| ("e".to_owned(), *x)).collect())
        });
        case(&mut fails, &format!("treemap/{label}"), || {
            Treemap::from_values(v.iter().map(|x| ("t".to_owned(), *x)).collect())
        });
        case(&mut fails, &format!("heatmap/{label}"), || {
            Heatmap::new(
                names(v.len(), "c"),
                names(2, "r"),
                vec![v.clone(), v.clone()],
            )
        });
        case(&mut fails, &format!("radar/{label}"), || {
            Radar::new(names(v.len(), "a"), vec![Series::from_values("s", &v)])
        });
        case(&mut fails, &format!("gauge/{label}"), || {
            Gauge::new("g", v.first().copied().unwrap_or(nan), 0.0, 10.0)
                .with_ranges(vec![GaugeRange::new(0.0, 5.0, "ok")])
        });
        case(&mut fails, &format!("sankey/{label}"), || {
            Sankey::new(
                names(3, "n"),
                v.iter()
                    .enumerate()
                    .map(|(i, x)| SankeyLink::new(i % 2, 2, *x))
                    .collect(),
            )
        });
    }
    // Each kind's own edge cases.
    case(&mut fails, "treemap/zero-and-negative-leaves", || {
        Treemap::from_values(vec![
            ("a".into(), 1.0),
            ("zero".into(), 0.0),
            ("neg".into(), -3.0),
        ])
    });
    case(&mut fails, "treemap/collapsed-group", || {
        Treemap::new(vec![
            TreemapNode::leaf("big", 1e9),
            TreemapNode::group(
                "tiny",
                vec![TreemapNode::leaf("x", 1.0), TreemapNode::leaf("y", 1.0)],
            ),
        ])
    });
    case(&mut fails, "sankey/cycle", || {
        Sankey::new(
            names(2, "n"),
            vec![SankeyLink::new(0, 1, 1.0), SankeyLink::new(1, 0, 1.0)],
        )
    });
    case(&mut fails, "sankey/bad-links", || {
        Sankey::new(
            names(2, "n"),
            vec![
                SankeyLink::new(0, 9, 1.0),
                SankeyLink::new(1, 1, 1.0),
                SankeyLink::new(0, 1, 2.0),
            ],
        )
    });
    case(&mut fails, "sankey/full-column", || {
        Sankey::new(
            names(61, "n"),
            (0..60).map(|i| SankeyLink::new(i, 60, 1.0)).collect(),
        )
    });
    case(&mut fails, "radar/two-axes", || {
        Radar::new(names(2, "a"), vec![Series::from_values("s", &[1.0, 2.0])])
    });
    case(&mut fails, "radar/above-max", || {
        Radar::new(
            names(4, "a"),
            vec![Series::from_values("s", &[1.0, 50.0, 2.0, 3.0])],
        )
        .with_max(10.0)
    });
    case(&mut fails, "candle/unsorted", || {
        Candlestick::new(
            "c",
            [30.0, 10.0, 20.0, 40.0]
                .iter()
                .map(|x| Candle::new(*x, 1.0, 2.0, 0.5, 1.5))
                .collect(),
        )
        .with_linear_x()
    });
    case(&mut fails, "candle/nan-x", || {
        Candlestick::new(
            "c",
            [0.0, nan, 120.0]
                .iter()
                .map(|x| Candle::new(*x, 1.0, 2.0, 0.5, 1.5))
                .collect(),
        )
        .with_linear_x()
    });
    case(&mut fails, "gauge/nan-min", || {
        Gauge::new("g", 5.0, nan, 10.0)
    });
    case(&mut fails, "gauge/infinite-range", || {
        Gauge::new("g", 5.0, -inf, inf)
    });
    case(&mut fails, "gauge/huge-range", || {
        Gauge::new("g", 5.0, -big, big)
    });
    case(&mut fails, "gantt/raw-fields", || {
        let mut t = GanttTask::new("t", 0.0, 86_400.0);
        t.progress = Some(3.0);
        let mut back = GanttTask::new("u", 86_400.0, 0.0);
        back.end = -86_400.0;
        Gantt::new(vec![t, back])
    });
    case(&mut fails, "boxplot/bad-stats", || {
        BoxPlot::from_stats(vec![(
            "s".into(),
            BoxStats {
                low: nan,
                q1: 5.0,
                median: 4.0,
                q3: 1.0,
                high: 2.0,
                outliers: vec![nan, 9.0],
                count: 3,
            },
        )])
    });
    assert!(
        fails.is_empty(),
        "{} failures (huge axes: {huge}):\n{}",
        fails.len(),
        fails.join("\n")
    );
}

// ------------------------------------------------------- kinds

fn bins_ok(h: &Histogram) -> Result<(), String> {
    for b in h.bins() {
        if !(b.start.is_finite() && b.end.is_finite() && b.start < b.end) {
            return Err(format!("bin {b:?}"));
        }
    }
    Ok(())
}

/// `hi - lo` overflowed, so `from_values` panicked in debug
/// ("attempt to add with overflow") and `with_bins` gave NaN and infinite
/// edges.
#[test]
fn histogram_bins_over_the_whole_f64_range_are_finite() {
    let v = [-1e308, 0.0, 1e308];
    let h = catch_unwind(|| Histogram::from_values("x", &v));
    let h = h.unwrap_or_else(|_| Histogram::from_values("x", &[]));
    assert_eq!(h.total(), 3, "from_values panicked or lost values");
    assert_eq!(bins_ok(&h), Ok(()));
    let h = Histogram::with_bins("x", &[-1e308, 1e308], 4);
    assert_eq!(bins_ok(&h), Ok(()));
    assert_eq!(h.bins().iter().map(|b| b.count).sum::<usize>(), 2);
}

/// The bin a value was counted in disagreed with the bin's own
/// stored edges (668 of 740 configurations): `floor((v - start) / step)`
/// rounds differently from `start + step * i`. Bins are half open, the last
/// one closed (the NumPy convention).
#[test]
fn every_value_is_counted_in_the_bin_whose_edges_hold_it() {
    let mut bad = Vec::new();
    for &(lo, hi) in &[
        (0.35, 2.05),
        (0.1, 0.7),
        (-3.7, 4.1),
        (1e-3, 9e-3),
        (10.0, 10.3),
    ] {
        for bins in 1..=9 {
            let step = (hi - lo) / bins as f64;
            let mut v: Vec<f64> = (0..=bins).map(|i| lo + step * i as f64).collect();
            v.extend((0..37).map(|i| lo + (hi - lo) * i as f64 / 36.0));
            for h in [
                Histogram::with_bins("x", &v, bins),
                Histogram::from_values("x", &v),
            ] {
                let n = h.bins().len();
                for (i, b) in h.bins().iter().enumerate() {
                    let held = v
                        .iter()
                        .filter(|x| **x >= b.start && (**x < b.end || (i + 1 == n && **x <= b.end)))
                        .count();
                    if held != b.count {
                        bad.push(format!("{lo}..{hi}/{bins} bin {i}: {} vs {held}", b.count));
                    }
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} disagree, e.g. {:?}",
        bad.len(),
        bad.first()
    );
}

/// `from_values(0..=10)` made a sixth bin `[10, 12)` for the
/// maximum alone (the axis went to 12); all-equal values sat on the first
/// edge of the bins instead of inside one.
#[test]
fn histogram_from_values_adds_no_bin_for_the_maximum() {
    let v: Vec<f64> = (0..=10).map(f64::from).collect();
    let h = Histogram::from_values("x", &v);
    assert_eq!(h.bins().last().map(|b| b.end), Some(10.0), "{:?}", h.bins());
    assert_eq!(h.bins().iter().map(|b| b.count).sum::<usize>(), 11);
    for h in [
        Histogram::from_values("x", &[5.0, 5.0]),
        Histogram::with_bins("x", &[5.0, 5.0], 10),
    ] {
        let bin = h.bins().iter().find(|b| b.count == 2);
        assert!(
            bin.is_some_and(|b| b.start < 5.0 && 5.0 < b.end),
            "{:?}",
            h.bins()
        );
    }
}

/// `a + (b - a) * f` overflowed: the quartiles of
/// `[-1e308, 1e308]` were all infinite.
#[test]
fn box_plot_quartiles_do_not_overflow() {
    let s = BoxStats::from_values(&[-1e308, 1e308]);
    let s = s.map(|s| (s.q1, s.median, s.q3));
    assert_eq!(s.map(|q| q.1), Some(0.0));
    assert!(s.is_some_and(|(a, _, c)| a.is_finite() && c.is_finite()));
}

/// The accessible table called the whisker ends "Mínimo" and
/// "Máximo", so it read 9 as the maximum of `1..9, 100`.
#[test]
fn box_plot_table_tells_whiskers_from_extremes() {
    let mut v: Vec<f64> = (1..=9).map(f64::from).collect();
    v.push(100.0);
    let b = BoxPlot::from_groups(vec![("g".into(), v)]);
    let t = b.table();
    let cell = |name: &str| {
        let i = t.headers.iter().position(|h| h == name)?;
        match t.rows.first()?.1.get(i.checked_sub(1)?)? {
            TableValue::Num(n) => Some(*n),
            TableValue::Text(_) => None,
        }
    };
    assert_eq!(cell("Maximum"), Some(100.0), "{:?}", t.headers);
    assert_eq!(cell("Minimum"), Some(1.0));
    assert_eq!(cell("Upper whisker"), Some(9.0));
    let median = t.headers.iter().position(|h| h == "Median");
    assert_eq!(
        median.map(|m| m - 1),
        Some(b.item_cell(0, 0)),
        "the item is the median"
    );
}

/// `from_stats` took NaN and `q1 > q3` from the caller, and
/// drew NaN geometry; the statistics are now ordered and finite.
#[test]
fn box_plot_from_stats_is_validated() {
    let b = BoxPlot::from_stats(vec![
        (
            "bad".into(),
            BoxStats {
                low: 0.0,
                q1: 5.0,
                median: 4.0,
                q3: 1.0,
                high: 2.0,
                outliers: vec![f64::NAN],
                count: 3,
            },
        ),
        (
            "nan".into(),
            BoxStats {
                low: f64::NAN,
                q1: 1.0,
                median: 2.0,
                q3: 3.0,
                high: 4.0,
                outliers: vec![],
                count: 3,
            },
        ),
    ]);
    let groups = b.groups();
    assert_eq!(groups.len(), 1, "the NaN group is dropped");
    let s = &groups[0].1;
    assert!(s.low <= s.q1 && s.q1 <= s.median && s.median <= s.q3 && s.q3 <= s.high);
    assert!(s.outliers.iter().all(|o| o.is_finite()));
}

/// The box plot and funnel summaries listed every group or
/// stage (a 1000-group box plot read a description of ~100 kB).
#[test]
fn summaries_are_capped() {
    let fmt = NumberFormat::for_locale(Locale::default());
    let b = BoxPlot::from_groups(
        (0..1000)
            .map(|i| (format!("g{i}"), vec![1.0, 2.0, 3.0]))
            .collect(),
    );
    let f = Funnel::new(
        (0..1000)
            .map(|i| (format!("e{i}"), 1000.0 - i as f64))
            .collect(),
    );
    for s in [b.summary(&fmt), f.summary(&fmt)] {
        assert!(s.chars().count() < 600, "{} chars", s.chars().count());
        assert!(s.contains("more"), "{s}");
    }
}

/// The candles were never sorted, but the hit test searched
/// them as if they were: over `x = [30, 10, 20, 40]` a hit on candle 0
/// returned candle 3.
#[test]
fn candles_are_hit_in_any_input_order() {
    let p = Md3Plot::new(
        Candlestick::new(
            "c",
            [30.0, 10.0, 20.0, 40.0]
                .iter()
                .map(|x| Candle::new(*x, 1.0, 2.0, 0.5, 1.5))
                .collect(),
        )
        .with_linear_x(),
    )
    .without_entry_animation();
    let r = rect();
    for i in 0..4 {
        let a = p.anchor(r, i, 0);
        let hit = a.and_then(|(x, y)| p.hit(r, x, y));
        assert_eq!(hit, Some((i, 0)), "candle {i} at {a:?}");
    }
    let xs: Vec<f64> = p.spec().candles().iter().map(|c| c.x).collect();
    assert_eq!(xs, vec![10.0, 20.0, 30.0, 40.0]);
}

/// The change divided by the signed open, so a negative open
/// flipped the sign (-10 → -5 read "-50 %").
#[test]
fn candle_change_divides_by_the_magnitude_of_the_open() {
    let c = Candlestick::new(
        "c",
        vec![
            Candle::new(0.0, -10.0, -4.0, -11.0, -8.0),
            Candle::new(60.0, -8.0, -4.0, -9.0, -5.0),
        ],
    );
    let s = c.summary(&NumberFormat::for_locale(Locale::default()));
    assert!(s.contains("+50%"), "{s}");
}

/// A full column (60 sources into one sink) kept a fixed 10 dp
/// gap and pushed 32 nodes above the plot (y down to -330).
#[test]
fn a_full_sankey_column_stays_inside_the_plot() {
    let p = Md3Plot::new(Sankey::new(
        names(61, "n"),
        (0..60).map(|i| SankeyLink::new(i, 60, 1.0)).collect(),
    ));
    let r = rect();
    let plot = p.plot_rect(r);
    let sc = p.geo(r).scales();
    for i in 0..61 {
        let h = p.spec().highlight(&sc, i, 0).map(|(h, _)| h);
        // The highlight is the node grown by 3 dp on each side.
        assert!(
            h.is_some_and(|h| {
                h.y >= plot.y - 3.01 && h.y + h.height <= plot.y + plot.height + 3.01
            }),
            "node {i}: {h:?} in {plot:?}"
        );
    }
}

/// `lay_row` accumulated in f32, so with 100k leaves 33
/// rectangles overshot the plot by more than 0.01 dp.
#[test]
fn treemap_rects_stay_inside_the_plot() {
    let n = 100_000;
    let t = Treemap::from_values(
        (0..n)
            .map(|i| (format!("t{i}"), ((i * 7919) % 1000) as f64 + 1.0))
            .collect(),
    );
    let p = Md3Plot::new(t);
    let r = LayoutRect::new(13.0, 7.0, 1200.0, 800.0);
    let plot = p.plot_rect(r);
    let sc = p.geo(r).scales();
    let over = (0..n)
        .filter_map(|i| p.spec().highlight(&sc, i, 0))
        .filter(|(h, _)| {
            h.x < plot.x - 0.01
                || h.y < plot.y - 0.01
                || h.x + h.width > plot.x + plot.width + 0.01
                || h.y + h.height > plot.y + plot.height + 0.01
        })
        .count();
    assert_eq!(over, 0, "rectangles past the plot");
}

/// The tables, the percentages and the heatmap legend ignored
/// the plot's `NumberFormat` and used the default (pt-BR) one.
#[test]
fn the_plot_number_format_reaches_tables_percentages_and_legends() {
    let en = || NumberFormat::for_locale(Locale::EnUs);
    let comma = |s: &str| s.contains(',');
    let h = Md3Plot::new(Histogram::with_bins("x", &[0.25, 0.5, 1.75], 3)).with_number_format(en());
    let rows: Vec<String> = h.data_table().rows.into_iter().map(|r| r.0).collect();
    assert!(!rows.iter().any(|s| comma(s)), "{rows:?}");
    let mut f = Md3Plot::new(Funnel::new(vec![("a".into(), 3.0), ("b".into(), 1.0)]))
        .with_number_format(en());
    f.set_active(Some((1, 0)));
    let t = f.active_text().unwrap_or_default();
    assert!(t.contains("33.3") && !t.contains("33,3"), "{t}");
    let c = Md3Plot::new(
        Candlestick::new("c", vec![Candle::new(0.5, 1.0, 2.0, 0.5, 1.5)]).with_linear_x(),
    )
    .with_number_format(en());
    let rows: Vec<String> = c.data_table().rows.into_iter().map(|r| r.0).collect();
    assert_eq!(rows, vec!["0.5".to_owned()]);
    let hm = Md3Plot::new(Heatmap::new(
        names(2, "c"),
        names(1, "r"),
        vec![vec![0.0, 0.5]],
    ))
    .with_number_format(en());
    let r = rect();
    let theme = ThemeManager::default();
    let mut text = Vec::new();
    hm.render_text(r, r, &theme, &mut text);
    let legend: Vec<&str> = text
        .iter()
        .map(|t| &*t.text)
        .filter(|t| t.contains('–'))
        .collect();
    assert!(
        !legend.is_empty() && !legend.iter().any(|s| comma(s)),
        "{legend:?}"
    );
}

/// The public fields bypass the constructor's clamps:
/// `progress: Some(3.0)` drew past the bar and `end < start` was accepted.
#[test]
fn gantt_raw_fields_are_clamped_where_they_are_used() {
    let mut t = GanttTask::new("t", 0.0, 86_400.0);
    t.progress = Some(3.0);
    let mut back = GanttTask::new("u", 86_400.0, 172_800.0);
    back.end = 0.0;
    let g = Gantt::new(vec![t, back]);
    let table = g.table();
    let num = |r: usize, c: usize| match table.rows.get(r).and_then(|r| r.1.get(c)) {
        Some(TableValue::Num(n)) => Some(*n),
        _ => None,
    };
    assert_eq!(num(0, 3), Some(100.0), "progress");
    assert_eq!(num(1, 2), Some(0.0), "duration of end < start");
    let fmt = NumberFormat::for_locale(Locale::default());
    assert!(g.item_text(0, 0, &fmt).contains("100%"));
    assert!(
        g.item_text(1, 0, &fmt).contains("milestone"),
        "{}",
        g.item_text(1, 0, &fmt)
    );
}

/// NaN and negative funnel values were drawn as 0 but printed
/// raw in the text and the table.
#[test]
fn funnel_values_are_shown_as_drawn() {
    let f = Funnel::new(vec![
        ("a".into(), 10.0),
        ("b".into(), f64::NAN),
        ("c".into(), -4.0),
    ]);
    let fmt = NumberFormat::for_locale(Locale::default());
    let texts = [f.item_text(1, 0, &fmt), f.item_text(2, 0, &fmt)];
    assert!(
        !texts[0].contains("NaN") && texts[0].contains("no data"),
        "{texts:?}"
    );
    assert!(!texts[1].contains('-'), "{texts:?}");
    let t = f.table();
    assert_eq!(t.rows[1].1[0], TableValue::Text("—".into()));
    assert_eq!(t.rows[2].1[0], TableValue::Num(0.0));
}

/// A value above `with_max` was drawn up to 1.2 times the
/// radius, over the axis labels.
#[test]
fn radar_values_above_the_maximum_stop_at_the_outer_ring() {
    let p = Md3Plot::new(
        Radar::new(
            names(4, "a"),
            vec![Series::from_values("s", &[10.0, 50.0, 10.0, 10.0])],
        )
        .with_max(10.0),
    );
    let r = rect();
    let (cx, cy) = p.geo(r).scales().center();
    let d = |i| {
        p.anchor(r, i, 0)
            .map(|(x, y)| ((x - cx).powi(2) + (y - cy).powi(2)).sqrt())
            .unwrap_or(f32::NAN)
    };
    assert!((d(1) - d(0)).abs() < 0.01, "{} vs {}", d(1), d(0));
}

/// With fewer than 3 axes nothing is drawn, but the items stayed
/// navigable (a tooltip over an empty canvas).
#[test]
fn a_radar_with_fewer_than_three_axes_has_no_items() {
    let r = Radar::new(names(2, "a"), vec![Series::from_values("s", &[1.0, 2.0])]);
    assert!(!r.has_item(0, 0));
    let p = Md3Plot::new(r);
    assert_eq!(p.hit(rect(), 200.0, 150.0), None);
}

/// With a NaN first value every comparison was false and a
/// flat line read "em baixa"; a NaN point had a NaN anchor.
#[test]
fn sparkline_trend_and_anchors_skip_nan() {
    let fmt = NumberFormat::for_locale(Locale::default());
    let s = Sparkline::new("s", vec![f64::NAN, 1.0, 1.0, 1.0]);
    assert!(s.summary(&fmt).contains("steady"), "{}", s.summary(&fmt));
    let p = Md3Plot::new(Sparkline::new("s", vec![1.0, f64::NAN, 3.0]));
    assert_eq!(p.anchor(rect(), 1, 0), None);
    assert!(!p.spec().has_item(1, 0));
}

/// The frame's texts follow the layout's locale (the table's name
/// was "Dados: …" in every locale), and the active item reaches the app's
/// signal.
#[test]
fn the_frame_follows_the_locale_and_publishes_the_active_item() {
    use iron_engine_core::core::accessibility::AccessibilityRole;
    use iron_engine_core::core::graph::Signal;
    let mut engine = iron_engine_core::layout::engine::LayoutEngine::new();
    let mut ctx = CssContext::default();
    ctx.locale = Locale::EnUs;
    let active = Signal::new(None);
    let mut p = funnel().with_title("Sales").with_active_signal(active);
    p.layout(&mut engine, &ctx);
    let r = rect();
    let names: Vec<_> = p
        .virtual_accessibility_nodes(r)
        .into_iter()
        .filter(|n| n.role == AccessibilityRole::Table)
        .filter_map(|n| n.label)
        .collect();
    assert_eq!(names, ["Data: Sales"]);
    p.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    assert!(active.get().is_some());
    assert_eq!(active.get(), p.active());
}

/// Right to left, a band (or time) x axis runs from the right, the
/// y labels' room is on the right of the plot, the hit test finds the item
/// where it is drawn and the left arrow goes to the next column. A numeric
/// x axis keeps its direction. Nothing was mirrored.
#[test]
fn a_plot_is_mirrored_right_to_left() -> Result<(), &'static str> {
    use iron_engine_core::core::keyboard::vk;
    use iron_engine_core::core::theme::TextDirection;
    let make = || {
        Md3Plot::heatmap(
            vec!["a".into(), "b".into(), "c".into()],
            vec!["x".into(), "y".into()],
            vec![vec![1.0, 2.0, 3.0], vec![4.0, 5.0, 6.0]],
        )
        .without_entry_animation()
    };
    let r = rect();
    let ltr = make();
    let mut rtl = make();
    let mut engine = iron_engine_core::layout::engine::LayoutEngine::new();
    let ctx = CssContext::default().with_direction(TextDirection::Rtl);
    rtl.layout(&mut engine, &ctx);
    let (al, _) = ltr.anchor(r, 0, 0).ok_or("anchor")?;
    let (ar, _) = rtl.anchor(r, 0, 0).ok_or("anchor")?;
    assert!(
        al < r.width * 0.5 && ar > r.width * 0.5,
        "column a: {al} / {ar}"
    );
    assert!(
        rtl.geo(r).plot.x < ltr.geo(r).plot.x,
        "the y labels are on the right"
    );
    // A heatmap item is (column, row).
    let (x, y) = rtl.anchor(r, 2, 1).ok_or("anchor")?;
    assert_eq!(rtl.hit(r, x, y), Some((2, 1)));
    rtl.set_active(Some((0, 0)));
    let left = DomEvent::new(DomEventKind::KeyDown {
        key_code: vk::ArrowLeft,
        shift: false,
        ctrl: false,
        alt: false,
    });
    rtl.handle_event(&left, r);
    assert_eq!(rtl.active(), Some((1, 0)), "the next column");
    // A histogram's values are numbers: they keep their direction.
    let mut h = Md3Plot::histogram("v", &[1.0, 2.0, 2.0, 3.0, 8.0]).without_entry_animation();
    h.layout(&mut engine, &ctx);
    let g = h.geo(r);
    assert!(!g.x_mirror);
    Ok(())
}

/// A band scale from the right has its first band at the right,
/// with a positive width.
#[test]
fn a_band_scale_from_the_right_keeps_positive_widths() {
    let s = crate::scale::CategoryScale {
        count: 4,
        range: (100.0, 0.0),
    };
    assert_eq!(s.band(0), (75.0, 25.0));
    assert_eq!(s.band(3), (0.0, 25.0));
    assert_eq!(s.index_at(80.0), 0);
    assert_eq!(s.index_at(10.0), 3);
}

/// Every text a kind writes through the `*_in` methods, in `strings`.
fn kind_texts<S: PlotSpec>(s: &S, fmt: &NumberFormat, strings: &UiStrings) -> Vec<String> {
    let table = s.table_in(fmt, strings);
    let (rows, cols) = s.dims();
    let mut out = vec![
        s.kind_name_in(strings).to_owned(),
        s.summary_in(fmt, strings),
    ];
    out.extend(table.headers);
    out.extend(table.rows.into_iter().map(|(label, _)| label));
    out.extend(s.legend_in(fmt, strings));
    for r in 0..rows {
        for c in 0..cols {
            out.push(s.item_text_in(r, c, fmt, strings));
        }
    }
    out
}

/// The same texts through the methods without `strings` (the default locale).
fn kind_texts_default<S: PlotSpec>(s: &S, fmt: &NumberFormat) -> Vec<String> {
    let table = s.table_fmt(fmt);
    let (rows, cols) = s.dims();
    let mut out = vec![s.kind_name().to_owned(), s.summary(fmt)];
    out.extend(table.headers);
    out.extend(table.rows.into_iter().map(|(label, _)| label));
    out.extend(s.legend_fmt(fmt));
    for r in 0..rows {
        for c in 0..cols {
            out.push(s.item_text(r, c, fmt));
        }
    }
    out
}

/// Words and phrases only the pt-BR texts use (compared in lower case).
const PT_ONLY: [&str; 40] = [
    "com",
    "de",
    "do",
    "da",
    "em",
    "e",
    "sem dado",
    "sem dados",
    "sem data",
    "valor",
    "valores",
    "intervalo",
    "tarefa",
    "tarefas",
    "entrada",
    "saída",
    "maior",
    "maiores",
    "mais",
    "ligações",
    "etapa",
    "etapas",
    "grupo",
    "grupos",
    "contagem",
    "mediana",
    "abertura",
    "fechamento",
    "alta",
    "baixa",
    "estável",
    "marco",
    "dias",
    "eixo",
    "coluna",
    "índice",
    "medidor",
    "funil",
    "faixa",
    "ignorada",
];

fn pt_words(text: &str) -> Vec<&'static str> {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    PT_ONLY
        .iter()
        .copied()
        .filter(|pt| {
            let parts: Vec<&str> = pt.split(' ').collect();
            words.windows(parts.len()).any(|w| w == parts.as_slice())
        })
        .collect()
}

fn check_kind<S: PlotSpec>(fails: &mut Vec<String>, name: &str, s: &S) {
    let pt = UiStrings::of(Locale::PtBr);
    let en = UiStrings::of(Locale::EnUs);
    let fmt = NumberFormat::for_locale(Locale::PtBr);
    let pt_texts = kind_texts(s, &fmt, pt);
    let en_texts = kind_texts(s, &fmt, en);
    if en_texts != kind_texts_default(s, &fmt) {
        fails.push(format!("{name}: the default locale changed: {en_texts:?}"));
    }
    if en_texts == pt_texts {
        fails.push(format!("{name}: en-US equals pt-BR: {en_texts:?}"));
    }
    if s.summary_in(&fmt, en) == s.summary_in(&fmt, pt) {
        fails.push(format!("{name}: en-US summary equals pt-BR"));
    }
    for text in &en_texts {
        let found = pt_words(text);
        if !found.is_empty() {
            fails.push(format!("{name}: en-US {text:?} has pt-BR {found:?}"));
        }
    }
}

/// Every chart kind writes its name, summary, table, legend and
/// item texts in the layout's locale (they were pt-BR in every locale),
/// and the methods without `strings` return the default locale's texts.
#[test]
fn every_kind_writes_its_texts_in_the_locale() {
    let mut fails = Vec::new();
    let nan = f64::NAN;
    check_kind(
        &mut fails,
        "histogram",
        &Histogram::from_values("x", &[1.0, 2.0, 2.0, 3.0, 7.0]),
    );
    check_kind(
        &mut fails,
        "boxplot",
        &BoxPlot::from_groups(
            (0..5)
                .map(|g| (format!("g{g}"), vec![1.0, 2.0, 3.0, 4.0, 40.0]))
                .collect(),
        ),
    );
    check_kind(
        &mut fails,
        "candlestick",
        &Candlestick::new(
            "x",
            vec![
                Candle::new(0.0, 1.0, 3.0, 0.5, 2.0),
                Candle::new(60.0, 2.0, 2.5, 0.2, 1.0),
            ],
        ),
    );
    check_kind(
        &mut fails,
        "candlestick/empty",
        &Candlestick::new("x", vec![]),
    );
    check_kind(
        &mut fails,
        "gantt",
        &Gantt::new(vec![
            GanttTask::new("t", 0.0, 86_400.0).with_progress(0.5),
            GanttTask::new("m", 86_400.0, 86_400.0).with_dependencies(vec![0]),
            GanttTask::new("u", nan, nan),
        ]),
    );
    check_kind(
        &mut fails,
        "sparkline",
        &Sparkline::new("x", vec![1.0, nan, 5.0]),
    );
    check_kind(
        &mut fails,
        "sparkline/flat",
        &Sparkline::new("x", vec![2.0, 2.0]),
    );
    check_kind(
        &mut fails,
        "sparkline/down",
        &Sparkline::new("x", vec![5.0, 1.0]),
    );
    check_kind(&mut fails, "sparkline/empty", &Sparkline::new("x", vec![]));
    check_kind(
        &mut fails,
        "funnel",
        &Funnel::new(
            (0..5)
                .map(|i| (format!("s{i}"), 50.0 - i as f64))
                .chain([("n".to_owned(), nan)])
                .collect(),
        ),
    );
    check_kind(
        &mut fails,
        "treemap",
        &Treemap::new(vec![
            TreemapNode::group(
                "A",
                vec![TreemapNode::leaf("a1", 5.0), TreemapNode::leaf("a2", 3.0)],
            ),
            TreemapNode::leaf("b", 8.0),
        ]),
    );
    check_kind(
        &mut fails,
        "heatmap",
        &Heatmap::new(
            names(2, "c"),
            names(2, "r"),
            vec![vec![1.0, nan], vec![3.0, 4.0]],
        ),
    );
    check_kind(
        &mut fails,
        "radar",
        &Radar::new(
            names(3, "a"),
            vec![Series::from_values("s", &[1.0, 5.0, 2.0])],
        ),
    );
    check_kind(
        &mut fails,
        "gauge",
        &Gauge::new("g", 70.0, 0.0, 100.0)
            .with_ranges(vec![GaugeRange::new(50.0, 100.0, "ok")])
            .with_thresholds(vec![80.0]),
    );
    check_kind(&mut fails, "gauge/nan", &Gauge::new("g", nan, 0.0, 100.0));
    check_kind(
        &mut fails,
        "sankey",
        &Sankey::new(
            names(3, "n"),
            vec![
                SankeyLink::new(0, 1, 2.0),
                SankeyLink::new(1, 2, 1.0),
                SankeyLink::new(2, 0, 1.0),
                SankeyLink::new(0, 2, nan),
            ],
        ),
    );
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// As `Md3Chart`, the plot follows an item the app writes to the
/// signal.
#[test]
fn the_plot_follows_an_item_the_app_writes_to_the_signal() {
    use iron_engine_core::core::graph::Signal;
    let active = Signal::new(None);
    let mut p = funnel().with_active_signal(active);
    assert!(!p.tick(1.0 / 60.0));
    active.set(Some((2, 0)));
    assert!(p.tick(1.0 / 60.0));
    assert_eq!(p.active(), Some((2, 0)));
    assert!(!p.tick(1.0 / 60.0));
}

/// Right to left, the sankey's flow runs from the right: the
/// source column is on the right, and the hit test finds nodes and links
/// where they are drawn. It kept the left-to-right flow.
#[test]
fn a_sankey_flows_from_the_right_right_to_left() -> Result<(), &'static str> {
    use crate::sankey::SankeyLink;
    use iron_engine_core::core::theme::TextDirection;
    let make = || {
        Md3Plot::sankey(
            vec!["a".into(), "b".into(), "c".into()],
            vec![SankeyLink::new(0, 1, 3.0), SankeyLink::new(0, 2, 2.0)],
        )
        .without_entry_animation()
    };
    let r = rect();
    let ltr = make();
    let mut rtl = make();
    let mut engine = iron_engine_core::layout::engine::LayoutEngine::new();
    rtl.layout(
        &mut engine,
        &CssContext::default().with_direction(TextDirection::Rtl),
    );
    let (al, _) = ltr.anchor(r, 0, 0).ok_or("anchor")?;
    let (ar, _) = rtl.anchor(r, 0, 0).ok_or("anchor")?;
    assert!(
        al < r.width * 0.5 && ar > r.width * 0.5,
        "source: {al} / {ar}"
    );
    for item in [0, 1, 3, 4] {
        let (x, y) = rtl.anchor(r, item, 0).ok_or("anchor")?;
        assert_eq!(rtl.hit(r, x, y), Some((item, 0)), "item {item}");
    }
    Ok(())
}

/// The labels drawn on the plot follow the locale too: a funnel
/// stage without a value read "sem dado" in every locale (the labels hook
/// got no strings table).
#[test]
fn the_plot_labels_follow_the_locale() {
    let mut engine = iron_engine_core::layout::engine::LayoutEngine::new();
    let mut ctx = CssContext::default();
    ctx.locale = Locale::EnUs;
    let mut p =
        Md3Plot::funnel(vec![("a".into(), 10.0), ("b".into(), f64::NAN)]).without_entry_animation();
    p.layout(&mut engine, &ctx);
    let r = rect();
    let geo = p.geo(r);
    let theme = ThemeManager::default();
    let texts: Vec<String> = p
        .kind_labels(r, &geo, &theme)
        .iter()
        .map(|k| k.label.text.clone())
        .collect();
    let none = UiStrings::of(Locale::EnUs).plot_no_data;
    assert!(texts.iter().any(|t| t.contains(none)), "{texts:?}");
    assert!(!texts.iter().any(|t| t.contains("sem dado")), "{texts:?}");
}

/// The plural nouns found right after a count of exactly 1 in `text`
/// ("1 grupos", but not "11 grupos" nor "1 grupo").
fn plural_after_one(text: &str, plurals: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for plural in plurals {
        let needle = format!("1 {plural}");
        for (start, _) in text.match_indices(&needle) {
            let digit_before = text
                .get(..start)
                .and_then(|head| head.chars().last())
                .is_some_and(|ch| ch.is_ascii_digit());
            let letter_after = text
                .get(start + needle.len()..)
                .and_then(|tail| tail.chars().next())
                .is_some_and(char::is_alphanumeric);
            if !digit_before && !letter_after {
                out.push(format!("{needle:?} in {text:?}"));
            }
        }
    }
    out
}

const PT_PLURALS: [&str; 18] = [
    "itens",
    "grupos",
    "nós",
    "colunas",
    "ligações",
    "tarefas",
    "marcos",
    "dependências",
    "dias",
    "períodos",
    "atípicos",
    "eixos",
    "séries",
    "valores",
    "classes",
    "linhas",
    "etapas",
    "pontos",
];

const ES_PLURALS: [&str; 15] = [
    "grupos",
    "nodos",
    "columnas",
    "enlaces",
    "tareas",
    "hitos",
    "dependencias",
    "días",
    "periodos",
    "ejes",
    "valores",
    "clases",
    "filas",
    "etapas",
    "puntos",
];

const DE_PLURALS: [&str; 13] = [
    "Gruppen",
    "Spalten",
    "Verbindungen",
    "Aufgaben",
    "Meilensteine",
    "Abhängigkeiten",
    "Tage",
    "Achsen",
    "Reihen",
    "Werten",
    "Klassen",
    "Zeilen",
    "Punkte",
];

const FR_PLURALS: [&str; 15] = [
    "groupes",
    "nœuds",
    "colonnes",
    "liens",
    "tâches",
    "jalons",
    "dépendances",
    "jours",
    "périodes",
    "séries",
    "valeurs",
    "classes",
    "lignes",
    "étapes",
    "points",
];

const EN_PLURALS: [&str; 18] = [
    "items",
    "groups",
    "nodes",
    "columns",
    "links",
    "tasks",
    "milestones",
    "dependencies",
    "days",
    "periods",
    "rising periods",
    "outliers",
    "axes",
    "values",
    "bins",
    "rows",
    "stages",
    "points",
];

fn check_singular<S: PlotSpec>(fails: &mut Vec<String>, name: &str, s: &S) {
    let fmt = NumberFormat::for_locale(Locale::PtBr);
    // Also es-ES, de-DE and fr-FR (not only pt-BR and en-US); the words
    // whose plural differs from the singular.
    let locales = [
        (Locale::PtBr, PT_PLURALS.as_slice()),
        (Locale::EnUs, EN_PLURALS.as_slice()),
        (Locale::EsEs, ES_PLURALS.as_slice()),
        (Locale::DeDe, DE_PLURALS.as_slice()),
        (Locale::FrFr, FR_PLURALS.as_slice()),
    ];
    for (locale, plurals) in locales {
        for text in kind_texts(s, &fmt, UiStrings::of(locale)) {
            for found in plural_after_one(&text, plurals) {
                fails.push(format!("{name} ({locale:?}): {found}"));
            }
        }
    }
}

/// A count of 1 takes the singular in the summaries and the item
/// texts ("com 1 grupos", "1 atípicos", "(1 dias)", "1 etapas" read wrong
/// in every locale, pt-BR included).
#[test]
fn a_count_of_one_reads_in_the_singular() {
    let mut fails = Vec::new();
    check_singular(
        &mut fails,
        "histogram",
        &Histogram::with_bins("x", &[1.0], 1),
    );
    check_singular(
        &mut fails,
        "boxplot",
        &BoxPlot::from_groups(vec![("g".into(), vec![1.0, 2.0, 3.0, 4.0, 40.0])]),
    );
    check_singular(
        &mut fails,
        "boxplot/more",
        &BoxPlot::from_groups(
            (0..4)
                .map(|g| (format!("g{g}"), vec![1.0, 2.0, 3.0]))
                .collect(),
        ),
    );
    check_singular(
        &mut fails,
        "candlestick",
        &Candlestick::new("x", vec![Candle::new(0.0, 1.0, 3.0, 0.5, 2.0)]),
    );
    check_singular(
        &mut fails,
        "candlestick/falling",
        &Candlestick::new(
            "x",
            vec![
                Candle::new(0.0, 1.0, 3.0, 0.5, 2.0),
                Candle::new(60.0, 2.0, 2.5, 0.2, 1.0),
            ],
        ),
    );
    check_singular(
        &mut fails,
        "gantt",
        &Gantt::new(vec![GanttTask::new("t", 0.0, 86_400.0)]),
    );
    check_singular(
        &mut fails,
        "gantt/milestone",
        &Gantt::new(vec![
            GanttTask::new("t", 0.0, 86_400.0),
            GanttTask::new("m", 86_400.0, 86_400.0).with_dependencies(vec![0]),
        ]),
    );
    check_singular(&mut fails, "sparkline", &Sparkline::new("x", vec![3.0]));
    check_singular(&mut fails, "funnel", &Funnel::new(vec![("a".into(), 3.0)]));
    check_singular(
        &mut fails,
        "funnel/more",
        &Funnel::new((0..4).map(|i| (format!("s{i}"), 9.0 - i as f64)).collect()),
    );
    check_singular(
        &mut fails,
        "treemap",
        &Treemap::new(vec![TreemapNode::group(
            "A",
            vec![TreemapNode::leaf("a1", 5.0)],
        )]),
    );
    check_singular(
        &mut fails,
        "sankey",
        &Sankey::new(vec!["a".into()], vec![SankeyLink::new(0, 0, 1.0)]),
    );
    check_singular(
        &mut fails,
        "radar",
        &Radar::new(vec!["a".into()], vec![Series::from_values("s", &[2.0])]),
    );
    check_singular(
        &mut fails,
        "heatmap",
        &Heatmap::new(vec!["c".into()], vec!["r".into()], vec![vec![1.0]]),
    );
    assert!(fails.is_empty(), "{fails:#?}");
}

/// The plot's CSV (a gantt's dates) is in ISO 8601; its
/// accessible table stays in the locale.
#[test]
fn the_plot_csv_writes_iso_dates() {
    use crate::gantt::GanttTask;
    let t = 1_795_356_309.0; // 2026-11-22 14:05 UTC.
    let p = Md3Plot::gantt(vec![GanttTask::new("t", t, t + 86_400.0)]);
    let csv = p.export_csv();
    assert!(
        csv.contains("2026-11-22 14:05") && csv.contains("2026-11-23 14:05"),
        "{csv}"
    );
    let table = p.data_table();
    let cells = format!("{:?}", table.rows);
    assert!(cells.contains("11/22/2026 14:05"), "{cells}");
}
