//! Cost of the crate's main paths, as the engine uses
//! them: a theme built from a seed and switched, colours solved and read
//! back, a seed taken from an image, tokens exported, and the motion engines
//! stepped as an animating frame steps them. Run it in release on a quiet
//! machine: `cargo test --release -p md3-design --test bench_r49 -- --nocapture`.
//! Time is noisy, so the rows listed in `BUDGETS` are asserted only when
//! `IRON_TIME_BUDGETS` is set (the battery's serial step).
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
// A timing table needs a real clock and a release build: native only.
#![cfg(not(target_arch = "wasm32"))]

use md3_design::color::scheme::{ContrastLevel, DynamicScheme, Variant};
use md3_design::color::{quantizer, Argb, Hct, TonalPalette};
use md3_design::motion::{CubicBezier, Ease, SpringPreset, SpringSolver, Timeline, Tween};
use md3_design::{DesignConfig, ThemeManager, ThemePreset};
use std::hint::black_box;
use std::sync::Mutex;
use std::time::Instant;

/// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
/// battery sets it, alone and in release).
fn time_budgets() -> bool {
    std::env::var_os("IRON_TIME_BUDGETS").is_some()
}

/// Per-call limits in nanoseconds, about 2.5 times what the row costs
/// in a release build, so a slower run still passes. In brackets, the
/// median of three runs.
const BUDGETS: &[(&str, f64)] = &[
    // (15.4 us)
    ("new theme from a seed", 40_000.0),
    // (625 ns)
    ("switch light and dark", 1_600.0),
    // (15.3 us)
    ("change the theme seed", 40_000.0),
    // (13.95 us)
    ("dynamic scheme (9 variants in rotation)", 35_000.0),
    // (14.6 us)
    ("apply a theme preset", 40_000.0),
    // (28.95 us)
    ("tokens to CSS variables", 75_000.0),
    // (877 ns)
    ("HCT -> ARGB (solver)", 2_200.0),
    // (1.11 ms)
    ("seed of a 256x256 picture", 2_800_000.0),
    // (2.24 us)
    ("timeline with 100 tweens (one frame)", 6_000.0),
];

/// The rows that went over their budget.
static OVER: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Best of five rounds, per call, in nanoseconds.
fn per_call(calls: u32, mut run: impl FnMut(u32)) -> f64 {
    let mut best = f64::MAX;
    for _ in 0..5 {
        let start = Instant::now();
        for i in 0..calls {
            run(i);
        }
        best = best.min(start.elapsed().as_nanos() as f64 / f64::from(calls));
    }
    best
}

fn row(name: &str, nanos: f64) {
    if let Some((_, limit)) = BUDGETS.iter().find(|(budgeted, _)| *budgeted == name) {
        if nanos >= *limit {
            OVER.lock()
                .unwrap()
                .push(format!("{name}: {nanos:.0} ns, limit {limit:.0} ns"));
        }
    }
    if nanos >= 1_000_000.0 {
        println!("{name:<46} {:>10.2} ms", nanos / 1e6);
    } else if nanos >= 1_000.0 {
        println!("{name:<46} {:>10.2} us", nanos / 1e3);
    } else {
        println!("{name:<46} {:>10.1} ns", nanos);
    }
}

fn seed(i: u32) -> Argb {
    Argb::from_u32(0xFF00_0000 | (i.wrapping_mul(2_654_435_761) & 0x00FF_FFFF))
}

/// A 256 x 256 picture with a few hundred distinct colours.
fn picture() -> Vec<u32> {
    (0..256u32 * 256)
        .map(|i| {
            let (x, y) = (i % 256, i / 256);
            0xFF00_0000 | ((x / 8 * 8) << 16) | ((y / 8 * 8) << 8) | ((x + y) / 16 * 8)
        })
        .collect()
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn cost_table() {
    println!("{:<46} {:>13}", "path", "per call");

    // Theme.
    row(
        "new theme from a seed",
        per_call(2_000, |i| {
            black_box(ThemeManager::new(
                seed(i),
                i % 2 == 0,
                ContrastLevel::Standard,
            ));
        }),
    );
    let mut theme = ThemeManager::new(seed(7), false, ContrastLevel::Standard);
    row(
        "switch light and dark",
        per_call(2_000, |_| {
            black_box(theme.toggle_dark_mode());
        }),
    );
    row(
        "change the theme seed",
        per_call(2_000, |i| theme.set_seed_color(seed(i))),
    );
    row(
        "dynamic scheme (9 variants in rotation)",
        per_call(2_000, |i| {
            let variant = [
                Variant::TonalSpot,
                Variant::Vibrant,
                Variant::Expressive,
                Variant::Neutral,
                Variant::Monochrome,
                Variant::Fidelity,
                Variant::Content,
                Variant::Rainbow,
                Variant::FruitSalad,
            ][i as usize % 9];
            black_box(DynamicScheme::from_seed_variant(
                seed(i),
                variant,
                i % 2 == 0,
                ContrastLevel::Standard,
            ));
        }),
    );
    let parent = ThemeManager::new(seed(11), false, ContrastLevel::Standard);
    let denser = md3_design::ThemeOverride::new().with_density(md3_design::UiDensity::Compact);
    row(
        "theme of a subtree that changes only the density",
        per_call(20_000, |_| {
            black_box(parent.derive(&denser));
        }),
    );
    let mut scaled = ThemeManager::new(seed(13), false, ContrastLevel::Standard);
    row(
        "system preference: text size",
        per_call(20_000, |i| {
            scaled.set_system_preferences(md3_design::SystemUiPreferences {
                text_scale_percent: Some(100 + (i % 2) as u16 * 25),
                ..Default::default()
            });
        }),
    );
    row(
        "set to the value it already had (density)",
        per_call(200_000, |_| {
            scaled.set_density(md3_design::UiDensity::default())
        }),
    );
    let metrics = scaled.ui_metrics();
    row(
        "metrics: font, line, height and padding",
        per_call(2_000_000, |i| {
            let m = black_box(&metrics);
            black_box(
                m.font_size(12 + i % 4) as f32
                    + m.text_height(20.0)
                    + m.row_height(40.0, 20.0, 8.0)
                    + m.padding(16.0),
            );
        }),
    );
    let presets = ThemePreset::all();
    row(
        "apply a theme preset",
        per_call(2_000, |i| {
            presets[i as usize % presets.len()].apply(&mut theme)
        }),
    );
    row(
        "tokens to CSS variables",
        per_call(2_000, |_| {
            black_box(theme.tokens().to_css_vars());
        }),
    );
    row(
        "default configuration (DesignConfig::material3)",
        per_call(20_000, |_| {
            black_box(DesignConfig::material3());
        }),
    );

    // Colour.
    row(
        "HCT -> ARGB (solver)",
        per_call(200_000, |i| {
            let f = f64::from(i);
            black_box(Hct::from_hct(f * 0.37 % 360.0, f * 0.11 % 120.0, f * 0.07 % 100.0).argb());
        }),
    );
    row(
        "ARGB -> HCT",
        per_call(200_000, |i| {
            black_box(Hct::from_argb(seed(i)));
        }),
    );
    let palette = TonalPalette::from_hue_and_chroma(270.0, 48.0);
    row(
        "tone of a tonal palette",
        per_call(200_000, |i| {
            black_box(palette.tone(f64::from(i % 101)));
        }),
    );
    row(
        "ARGB -> linear RGBA f32 (one colour when painting)",
        per_call(2_000_000, |i| {
            black_box(seed(i).to_linear_f32_rgba());
        }),
    );
    println!(
        "{:<46} {:>10} B",
        "size of UiMetrics",
        std::mem::size_of::<md3_design::UiMetrics>()
    );
    println!(
        "{:<46} {:>10} B",
        "size of ThemeManager",
        std::mem::size_of::<ThemeManager>()
    );
    let pixels = picture();
    row(
        "seed of a 256x256 picture",
        per_call(10, |_| {
            black_box(quantizer::extract_seed_colors_scored(&pixels, 4));
        }),
    );

    // Motion.
    let mut spring = SpringSolver::new(0.0, SpringPreset::DefaultSpatial);
    row(
        "spring step",
        per_call(2_000_000, |i| {
            if i % 30 == 0 {
                spring.set_target(if i % 60 == 0 { 400.0 } else { 0.0 });
            }
            black_box(spring.step(1.0 / 120.0));
        }),
    );
    let curve = CubicBezier::new(0.2, 0.0, 0.0, 1.0);
    row(
        "Bezier curve (one value)",
        per_call(2_000_000, |i| {
            black_box(curve.evaluate((i % 1000) as f32 / 1000.0));
        }),
    );
    let ease = Ease::linear();
    row(
        "linear ease (one value)",
        per_call(2_000_000, |i| {
            black_box(ease.sample((i % 1000) as f32 / 1000.0));
        }),
    );
    let mut timeline = Timeline::new().with_repeat(u32::MAX);
    for k in 0..100 {
        timeline.add(
            Tween::from_to(0.0f32, 1.0)
                .with_duration(0.3 + k as f32 * 0.01)
                .with_target(|v| {
                    black_box(*v);
                }),
            k as f32 * 0.005,
        );
    }
    row(
        "timeline with 100 tweens (one frame)",
        per_call(20_000, |_| {
            black_box(timeline.tick(1.0 / 120.0));
        }),
    );
    if time_budgets() {
        let over = OVER.lock().unwrap();
        assert!(over.is_empty(), "rows over budget: {over:#?}");
    }
}
