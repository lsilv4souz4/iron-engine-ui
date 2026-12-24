//! Clipping by the zoom window: fix of the order test and interleaved
//! measurement (clipping + decimation against decimation of the whole series).

use super::curve::{decimate, visible_range, x_sorted};
use crate::scale::LinearScale;

#[path = "../../../../benchmarks/iron-bench/src/stats.rs"]
#[allow(dead_code)]
mod stats;

fn series(n: usize) -> Vec<(f64, f64)> {
    (0..n)
        .map(|i| {
            let x = i as f64;
            (x, (x * 0.013).sin() * 50.0 + (x * 0.37).cos() * 7.0)
        })
        .collect()
}

/// Old clipping: it only looked at the first 64 pairs to decide the order.
fn old_range(points: &[(f64, f64)], x0: f64, x1: f64) -> (usize, usize) {
    let sorted = !points.windows(2).take(64).any(|w| w[1].0 < w[0].0);
    visible_range(points, x0, x1, sorted)
}

#[test]
fn sorted_series_keeps_the_same_window() {
    let pts = series(10_000);
    assert!(x_sorted(&pts));
    for (x0, x1) in [
        (0.0, 9_999.0),
        (100.0, 200.0),
        (5_000.5, 5_001.5),
        (-5.0, 3.0),
    ] {
        assert_eq!(
            visible_range(&pts, x0, x1, x_sorted(&pts)),
            old_range(&pts, x0, x1)
        );
    }
}

#[test]
fn late_out_of_order_point_is_not_dropped() {
    // Sorted, except index 300 (after the first 64), with x = 700.5.
    let mut pts = series(1_000);
    if let Some(p) = pts.get_mut(300) {
        *p = (700.5, 999.0);
    }
    assert!(!x_sorted(&pts));
    let (lo, hi) = visible_range(&pts, 700.0, 701.0, x_sorted(&pts));
    assert!(
        (lo..hi).contains(&300),
        "the out-of-order point stays in the drawing"
    );
    let (lo, hi) = old_range(&pts, 700.0, 701.0);
    assert!(!(lo..hi).contains(&300), "o recorte antigo o perdia");
}

#[test]
fn nan_x_counts_as_unsorted() {
    assert!(!x_sorted(&[(0.0, 0.0), (f64::NAN, 1.0), (2.0, 2.0)]));
    assert!(x_sorted(&[]));
}

fn draw_cost(pts: &[(f64, f64)], x0: f64, x1: f64, window: bool) -> usize {
    let xs = LinearScale::new((x0, x1), (0.0, 800.0));
    let ys = LinearScale::new((-60.0, 60.0), (300.0, 0.0));
    let (lo, hi) = if window {
        visible_range(pts, x0, x1, true)
    } else {
        (0, pts.len())
    };
    let v = pts.get(lo..hi).unwrap_or(&[]);
    decimate(v, &xs, &ys, 1600).len()
}

/// `cargo test -p md3-charts --release -- --ignored window_bench --nocapture`
#[test]
#[ignore = "measurement: run with --release -- --ignored --nocapture"]
fn window_bench() {
    use std::time::Instant;
    for n in [100_000usize, 1_000_000] {
        let pts = series(n);
        for zoom in [0.01f64, 0.10, 1.0] {
            let w = n as f64 * zoom;
            let x0 = (n as f64 - w) / 2.0;
            let x1 = x0 + w;
            let (mut a, mut b) = (Vec::new(), Vec::new());
            for round in 0..30 {
                // Interleaved: the order alternates every round.
                for k in 0..2 {
                    let window = (round + k) % 2 == 0;
                    let t = Instant::now();
                    std::hint::black_box(draw_cost(&pts, x0, x1, window));
                    let us = t.elapsed().as_secs_f64() * 1e6;
                    if window { &mut b } else { &mut a }.push(us);
                }
            }
            let c = stats::change(&a, &b);
            println!(
                "n={n} zoom={:>3}% inteira={:.0}us recorte={:.0}us razao={:.3} [{:.3};{:.3}] significativo={}",
                zoom * 100.0,
                stats::median(&a),
                stats::median(&b),
                c.ratio_median,
                c.ci_low,
                c.ci_high,
                c.significant
            );
        }
    }
}
