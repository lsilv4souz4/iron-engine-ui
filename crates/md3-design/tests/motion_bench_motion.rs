//! Manual measurements:
//! `cargo test -p md3-design --release --test motion_bench_motion -- --ignored --nocapture`.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;
use md3_design::motion::{CalendarEngine, CubicBezier, SpringPreset, SpringSolver};
use std::time::Instant;

/// f64 reference by bisection (slow and exact).
pub fn reference(c: &CubicBezier, x: f64) -> f64 {
    let f = |t: f64, p1: f64, p2: f64| {
        let u = 1.0 - t;
        3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t
    };
    let (x1, x2) = (
        f64::from(c.x1.clamp(0.0, 1.0)),
        f64::from(c.x2.clamp(0.0, 1.0)),
    );
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        if f(mid, x1, x2) < x {
            lo = mid
        } else {
            hi = mid
        }
    }
    f(0.5 * (lo + hi), f64::from(c.y1), f64::from(c.y2))
}

fn curves() -> Vec<CubicBezier> {
    let mut v = vec![
        CubicBezier::emphasized(),
        CubicBezier::emphasized_decelerate(),
        CubicBezier::emphasized_accelerate(),
        CubicBezier::standard_decelerate(),
        CubicBezier::standard_accelerate(),
        CubicBezier::new(0.0, 0.0, 1.0, 1.0),
        CubicBezier::new(1.0, 0.0, 0.0, 1.0),
        CubicBezier::new(0.9, 0.1, 0.1, 0.9),
        CubicBezier::new(0.68, -0.6, 0.32, 1.6),
        CubicBezier::new(1.0, 0.0, 1.0, 0.0),
        CubicBezier::new(0.0, 1.0, 0.0, 1.0),
    ];
    let mut s = 12345u32;
    let mut r = move || {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (s >> 8) as f32 / 16_777_216.0
    };
    for _ in 0..200 {
        let (a, b, c, d) = (r(), r(), r(), r());
        v.push(CubicBezier::new(a, b * 2.0 - 0.5, c, d * 2.0 - 0.5));
    }
    v
}

#[test]
#[ignore = "measurement: run with --release -- --ignored --nocapture"]
fn bezier_accuracy_and_cost() {
    let cs = curves();
    let mut worst = (0.0f64, CubicBezier::standard(), 0.0f64);
    for c in &cs {
        for i in 0..=2000 {
            let x = f64::from(i) / 2000.0;
            let e = (f64::from(c.evaluate(x as f32)) - reference(c, x)).abs();
            if e > worst.0 {
                worst = (e, *c, x);
            }
        }
    }
    println!(
        "bezier worst error {:.3e} at {:?} x={}",
        worst.0, worst.1, worst.2
    );
    let c = CubicBezier::emphasized_decelerate();
    let n = 2_000_000u32;
    let t = Instant::now();
    let mut acc = 0.0f32;
    for i in 0..n {
        acc += c.evaluate((i % 1000) as f32 / 1000.0);
    }
    println!(
        "bezier evaluate {:.1} ns/call ({acc})",
        t.elapsed().as_nanos() as f64 / f64::from(n)
    );
}

#[test]
#[ignore = "measurement: run with --release -- --ignored --nocapture"]
fn spring_and_calendar_cost() {
    let n = 2_000_000u32;
    let mut s = SpringSolver::new(0.0, SpringPreset::DefaultSpatial);
    let t = Instant::now();
    let mut steps = 0u32;
    while steps < n {
        s.set_target(if steps.is_multiple_of(2) { 400.0 } else { 0.0 });
        s.velocity += 1.0;
        for _ in 0..30 {
            s.step(1.0 / 120.0);
            steps += 1;
        }
    }
    println!(
        "spring step {:.1} ns ({})",
        t.elapsed().as_nanos() as f64 / f64::from(steps),
        s.position
    );
    let t = Instant::now();
    let mut acc = 0u32;
    for i in 0..200_000 {
        let g = CalendarEngine::generate_month(1900 + i % 300, (i % 12) as u8 + 1);
        acc += u32::from(g.cells[20].day);
    }
    println!(
        "generate_month {:.1} ns ({acc})",
        t.elapsed().as_nanos() as f64 / 200_000.0
    );
}

/// Rows for a long staggered timeline, springs of several presets stepped
/// in turn, a curve through `Ease`, and the per-property keyframes.
#[test]
#[ignore = "measurement: run with --release -- --ignored --nocapture"]
fn r49_motion_cost() {
    use md3_design::motion::{Ease, Keyframes, PropertyKeyframes, Timeline, Tween};
    use std::hint::black_box;

    let mut timeline = Timeline::new().with_repeat(u32::MAX);
    for k in 0..1000 {
        timeline.add(
            Tween::from_to(0.0f32, 1.0)
                .with_duration(0.3)
                .with_target(|v| {
                    black_box(*v);
                }),
            k as f32 * 0.02,
        );
    }
    let n = 20_000u32;
    let t = Instant::now();
    for _ in 0..n {
        black_box(timeline.tick(1.0 / 120.0));
    }
    println!(
        "timeline 1000 staggered tweens {:.2} us/tick",
        t.elapsed().as_nanos() as f64 / f64::from(n) / 1000.0
    );

    let presets = [
        SpringPreset::FastSpatial,
        SpringPreset::DefaultSpatial,
        SpringPreset::SlowSpatial,
        SpringPreset::FastEffects,
        SpringPreset::DefaultEffects,
        SpringPreset::SlowEffects,
    ];
    let mut springs = presets.map(|p| SpringSolver::new(0.0, p));
    let n = 2_000_000u32;
    let t = Instant::now();
    for i in 0..n {
        let spring = &mut springs[(i % 6) as usize];
        if i % 180 < 6 {
            spring.set_target(if i % 360 < 6 { 400.0 } else { 0.0 });
        }
        black_box(spring.step(1.0 / 120.0));
    }
    println!(
        "spring step, six presets in turn {:.1} ns",
        t.elapsed().as_nanos() as f64 / f64::from(n)
    );

    // The worst case for anything kept between steps: no two steps alike.
    let mut springs = presets.map(|p| SpringSolver::new(0.0, p));
    let t = Instant::now();
    for i in 0..n {
        let spring = &mut springs[(i % 6) as usize];
        if i % 180 < 6 {
            spring.set_target(if i % 360 < 6 { 400.0 } else { 0.0 });
        }
        black_box(spring.step(1.0 / 120.0 + (i % 997) as f32 * 1e-6));
    }
    println!(
        "spring step, a new frame length every step {:.1} ns",
        t.elapsed().as_nanos() as f64 / f64::from(n)
    );

    let ease = Ease::emphasized_decelerate();
    let t = Instant::now();
    let mut acc = 0.0f32;
    for i in 0..n {
        acc += ease.sample((i % 1000) as f32 / 1000.0);
    }
    println!(
        "bezier through Ease {:.1} ns ({acc})",
        t.elapsed().as_nanos() as f64 / f64::from(n)
    );

    let tracks = PropertyKeyframes::new()
        .with_track("x", Keyframes::even([0.0, 10.0, 0.0]))
        .with_track("y", Keyframes::even([0.0, 5.0, 20.0]))
        .with_track("opacity", Keyframes::even([0.0, 1.0]))
        .with_track("scale", Keyframes::even([1.0, 1.2, 1.0]));
    let n = 1_000_000u32;
    let t = Instant::now();
    let mut acc = 0.0f32;
    for i in 0..n {
        acc += tracks
            .sample((i % 1000) as f32 / 1000.0)
            .get("scale")
            .unwrap_or(0.0);
    }
    println!(
        "property keyframes sample (4 tracks) {:.1} ns ({acc})",
        t.elapsed().as_nanos() as f64 / f64::from(n)
    );
}
