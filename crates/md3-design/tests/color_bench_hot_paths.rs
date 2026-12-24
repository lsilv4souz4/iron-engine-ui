//! HCT solver: the previous bisection (copy below) against the MCU's analytic
//! solver — count of colors that changed and interleaved before/after measurement with the
//! iron-bench `change()` verdict.
//!
//! Measure: `cargo test -p md3-design --release --test color_bench_hot_paths -- --ignored --nocapture`

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

#[allow(dead_code)]
#[path = "../../../benchmarks/iron-bench/src/stats.rs"]
mod stats;

use md3_design::color::cam16::Cam16;
use md3_design::color::viewing_conditions::ViewingConditions;
use md3_design::color::{Argb, TonalPalette};
use std::hint::black_box;
use std::time::Instant;

/// Literal copy of the previous bisection solver (the old `HueInverse` gave
/// the same result bit for bit), via the public API.
fn legacy_solve(hue: f64, chroma: f64, tone: f64) -> Argb {
    let tone = tone.clamp(0.0, 100.0);
    if tone < 1e-4 {
        return Argb::BLACK;
    }
    if tone > 99.9999 {
        return Argb::WHITE;
    }
    let hue = {
        let d = hue % 360.0;
        if d < 0.0 {
            d + 360.0
        } else {
            d
        }
    };
    let y_target = Argb::y_from_lstar(tone);
    if chroma < 1e-4 {
        return Argb::from_xyz(y_target * 0.95047, y_target, y_target * 1.08883);
    }
    let vc = ViewingConditions::standard();
    let xyz_for = |c: f64| -> [f64; 3] {
        let (mut lo, mut hi) = (0.0_f64, 100.0_f64);
        let mut xyz = [0.0; 3];
        for _ in 0..40 {
            let j = (lo + hi) / 2.0;
            xyz = Cam16::from_jch(j, c, hue).to_xyz_in_viewing_conditions(&vc);
            if xyz[1] < y_target {
                lo = j;
            } else {
                hi = j;
            }
        }
        xyz
    };
    let in_gamut = |[x, y, z]: [f64; 3]| {
        let r = 3.2413774792388685 * x - 1.5376652402851851 * y - 0.49885366846268053 * z;
        let g = -0.9691452513005321 * x + 1.8758853451067872 * y + 0.0415559265582928 * z;
        let b = 0.05562093689691305 * x - 0.20395524564742123 * y + 1.0569715142428786 * z;
        [r, g, b].iter().all(|&c| (-0.01..=100.01).contains(&c))
    };
    let full = xyz_for(chroma);
    if in_gamut(full) {
        return Argb::from_xyz(full[0], full[1], full[2]);
    }
    let (mut lo, mut hi) = (0.0_f64, chroma);
    let mut best = xyz_for(0.0);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        let candidate = xyz_for(mid);
        if in_gamut(candidate) {
            best = candidate;
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Argb::from_xyz(best[0], best[1], best[2])
}

fn grid() -> Vec<(f64, f64, f64)> {
    let mut v = Vec::new();
    for h in (0..360).step_by(15) {
        for c in [0.0, 4.0, 16.0, 36.0, 48.0, 84.0, 120.0, 200.0] {
            for t in [0.0, 5.0, 10.0, 25.0, 40.0, 50.0, 70.0, 90.0, 99.0, 100.0] {
                v.push((f64::from(h) + 0.37, c, t));
            }
        }
    }
    v
}

/// How many colors of the MCU reference table changed with the analytic
/// solver relative to the previous bisection, and by how much.
/// `cargo test -p md3-design --test color_bench_hot_paths -- --nocapture changes`
#[test]
fn analytic_solver_changes_against_bisection() {
    let (mut total, mut changed, mut max_diff, mut big) = (0, 0, 0u8, 0);
    let mut legacy_exact = 0;
    for l in include_str!("data/hct_reference.txt").lines() {
        if l.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = l.split_whitespace().collect();
        let (h, c, t): (f64, f64, f64) = (
            f[0].parse().unwrap(),
            f[1].parse().unwrap(),
            f[2].parse().unwrap(),
        );
        let mcu = Argb(u32::from_str_radix(f[3], 16).unwrap());
        let old = legacy_solve(h, c, t);
        let new = TonalPalette::from_hue_and_chroma(h, c).tone(t);
        total += 1;
        legacy_exact += usize::from(old == mcu);
        if old != new {
            changed += 1;
            let d = old
                .r()
                .abs_diff(new.r())
                .max(old.g().abs_diff(new.g()))
                .max(old.b().abs_diff(new.b()));
            max_diff = max_diff.max(d);
            big += usize::from(d > 1);
        }
    }
    println!(
        "{changed}/{total} colors changed ({big} by more than 1 per channel, max {max_diff}); \
         old bisection identical to the MCU in {legacy_exact}/{total}"
    );
}

#[test]
#[ignore = "measurement: run with --release -- --ignored --nocapture"]
fn bench_solver_interleaved() {
    let g = grid();
    let run = |new: bool| -> f64 {
        let start = Instant::now();
        for &(h, c, t) in &g {
            if new {
                black_box(TonalPalette::from_hue_and_chroma(h, c).tone(black_box(t)));
            } else {
                black_box(legacy_solve(h, c, black_box(t)));
            }
        }
        start.elapsed().as_secs_f64() * 1e3
    };
    run(false);
    run(true);
    let (mut before, mut after) = (Vec::new(), Vec::new());
    for _ in 0..30 {
        before.push(run(false));
        after.push(run(true));
    }
    let ch = stats::change(&before, &after);
    println!(
        "before {:.2} ms, after {:.2} ms, ratio {:.3} CI95 [{:.3}, {:.3}] significant={}",
        stats::median(&before),
        stats::median(&after),
        ch.ratio_median,
        ch.ci_low,
        ch.ci_high,
        ch.significant
    );
}
