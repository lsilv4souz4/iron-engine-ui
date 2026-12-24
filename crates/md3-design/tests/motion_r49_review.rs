//! Fixes in the motion engines, one test each.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use md3_design::motion::ripple::{RipplePhase, RippleState};
use md3_design::motion::{
    At, CubicBezier, Ease, EaseMode, JitterTaper, MotionScheme, Playable, SpringPreset,
    SpringSolver, Stagger, StaggerFrom, StepPosition, Timeline, TimelineDefaults, Tween,
};
use std::cell::Cell;
use std::rc::Rc;

const PRESETS: [SpringPreset; 6] = [
    SpringPreset::FastSpatial,
    SpringPreset::DefaultSpatial,
    SpringPreset::SlowSpatial,
    SpringPreset::FastEffects,
    SpringPreset::DefaultEffects,
    SpringPreset::SlowEffects,
];

/// Frames until `step` returns `false`, and the first frame whose position
/// is within the rest threshold of the target.
fn frames(mut spring: SpringSolver, dt: f32) -> (i32, i32) {
    let mut within = None;
    let mut frame = 0;
    loop {
        frame += 1;
        assert!(frame < 100_000, "spring never settled");
        let moving = spring.step(dt);
        if within.is_none() && (spring.position - spring.target).abs() < spring.rest_threshold {
            within = Some(frame);
        }
        if !moving {
            return (frame, within.unwrap_or(frame));
        }
    }
}

fn spring(stiffness: f32, damping_ratio: f32, from: f32, to: f32, threshold: f32) -> SpringSolver {
    SpringSolver {
        position: from,
        target: to,
        velocity: 0.0,
        stiffness,
        damping_ratio,
        mass: 1.0,
        rest_threshold: threshold,
    }
}

// ---- 1. the spring rests when nothing visible is left --------------------

/// A critical spring 0 -> 60 dp with a 0.1 dp threshold: once the position is
/// within the threshold, what is left to travel is too, so the spring must
/// stop asking for frames (it compared the speed in dp/s to 0.1 dp before
/// and ran several frames longer).
#[test]
fn spring_stops_asking_for_frames_once_within_the_threshold() {
    for (stiffness, bound) in [(1600.0, 1), (700.0, 2), (180.0, 3)] {
        let (rest, within) = frames(spring(stiffness, 1.0, 0.0, 60.0, 0.1), 1.0 / 60.0);
        assert!(
            rest - within <= bound,
            "k={stiffness}: rests at frame {rest}, within the threshold at frame {within}"
        );
    }
}

/// Resting is decided by the state, not by the frame length: the time to rest
/// is the same at 60 and 240 Hz, up to one 60 Hz frame.
#[test]
fn spring_rest_time_does_not_depend_on_the_frame_length() {
    for preset in PRESETS {
        let mut solver = SpringSolver::new(0.0, preset);
        solver.set_target(1.0);
        let slow = frames(solver, 1.0 / 60.0).0 as f32 / 60.0;
        let fast = frames(solver, 1.0 / 240.0).0 as f32 / 240.0;
        assert!(
            (slow - fast).abs() <= 1.0 / 60.0 + 1e-4,
            "{preset:?}: {slow} vs {fast}"
        );
    }
}

/// At rest the spring is exactly on its target, and it never rests while it
/// is crossing the target at speed.
#[test]
fn spring_rest_is_exact_and_not_fooled_by_a_crossing() {
    let mut solver = spring(800.0, 0.2, 0.0, 60.0, 0.1);
    let mut crossings = 0;
    let mut last = solver.position - solver.target;
    while solver.step(1.0 / 240.0) {
        let offset = solver.position - solver.target;
        if offset.signum() != last.signum() {
            crossings += 1;
        }
        last = offset;
    }
    assert!(crossings > 3, "an underdamped spring swings: {crossings}");
    assert_eq!(solver.position, 60.0);
    assert_eq!(solver.velocity, 0.0);
    // Sitting on the target but moving fast: not at rest.
    let mut moving = spring(800.0, 0.2, 60.0, 60.0, 0.1);
    moving.velocity = 50.0;
    assert!(moving.step(1.0 / 240.0));
    assert!(moving.settling_duration() > 0.0);
}

/// `settling_duration` predicts the instant `step` rests.
#[test]
fn settling_duration_agrees_with_stepping_after_the_rest_change() {
    for (stiffness, zeta) in [(1600.0, 1.0), (700.0, 0.9), (800.0, 0.6), (300.0, 1.8)] {
        let solver = spring(stiffness, zeta, 0.0, 60.0, 0.1);
        let predicted = solver.settling_duration();
        let stepped = frames(solver, 0.001).0 as f32 * 0.001;
        assert!(
            (predicted - stepped).abs() <= 0.003,
            "k={stiffness} zeta={zeta}: {predicted} vs {stepped}"
        );
    }
}

/// Frames to rest of each preset and of the scroll overscroll spring
/// (informative: `-- --ignored --nocapture`).
#[test]
#[ignore = "a report, not a check: run with -- --ignored --nocapture"]
fn report_spring_frames_to_rest() {
    for scheme in [MotionScheme::Standard, MotionScheme::Expressive] {
        for preset in PRESETS {
            let (stiffness, zeta) = preset.params_for(scheme);
            let (rest, within) = frames(spring(stiffness, zeta, 0.0, 1.0, 0.001), 1.0 / 60.0);
            println!("{scheme:?} {preset:?} 0->1 th 0.001: rest {rest}, within {within}");
        }
    }
    // crates/iron-engine-core/src/core/scroll_controller/physics.rs: k = 180,
    // critical, 0.1 dp, a 60 dp stretch going back to 0.
    for dt in [1.0 / 60.0, 1.0 / 120.0] {
        let (rest, within) = frames(spring(180.0, 1.0, 60.0, 0.0, 0.1), dt);
        println!("overscroll 60->0 th 0.1 dt {dt}: rest {rest}, within {within}");
    }
    let (rest, within) = frames(spring(1600.0, 1.0, 0.0, 60.0, 0.1), 1.0 / 60.0);
    println!("critical k=1600 0->60 th 0.1: rest {rest}, within {within}");
}

// ---- 2. the step: same numbers as the closed form -------------------------

/// The closed-form step as it was written before the fix (reference).
fn reference_step(s: &SpringSolver, dt: f32) -> (f64, f64) {
    let x0 = f64::from(s.position - s.target);
    let v0 = f64::from(s.velocity);
    let dt = f64::from(dt);
    let omega_0 = (f64::from(s.stiffness) / f64::from(s.mass)).sqrt();
    let zeta = f64::from(s.damping_ratio.max(0.05));
    if (zeta - 1.0).abs() < 1e-4 {
        let decay = (-omega_0 * dt).exp();
        let c2 = v0 + omega_0 * x0;
        ((x0 + c2 * dt) * decay, (v0 - omega_0 * c2 * dt) * decay)
    } else if zeta < 1.0 {
        let omega_d = omega_0 * (1.0 - zeta * zeta).sqrt();
        let decay = (-zeta * omega_0 * dt).exp();
        let (sin, cos) = ((omega_d * dt).sin(), (omega_d * dt).cos());
        let c2 = (v0 + zeta * omega_0 * x0) / omega_d;
        let x = decay * (x0 * cos + c2 * sin);
        (
            x,
            -zeta * omega_0 * x + decay * (-x0 * omega_d * sin + c2 * omega_d * cos),
        )
    } else {
        let s = (zeta * zeta - 1.0).sqrt();
        let r1 = -omega_0 / (zeta + s);
        let r2 = -omega_0 * (zeta + s);
        let c2 = (v0 - r1 * x0) / (r2 - r1);
        let c1 = x0 - c2;
        let (e1, e2) = ((r1 * dt).exp(), (r2 * dt).exp());
        (c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
    }
}

fn random(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 8) as f32 / 16_777_216.0
}

/// 1,000 random springs: one step lands where the reference formula does.
#[test]
fn spring_step_matches_the_reference_formula() {
    let mut seed = 49u32;
    let mut moving = 0;
    for case in 0..1000 {
        let zeta = match case % 4 {
            0 => 1.0,
            1 => 0.05 + random(&mut seed) * 0.94,
            2 => 1.01 + random(&mut seed) * 3.0,
            _ => random(&mut seed) * 2.0,
        };
        let mut solver = SpringSolver {
            position: random(&mut seed) * 200.0 - 100.0,
            target: random(&mut seed) * 200.0 - 100.0,
            velocity: random(&mut seed) * 2000.0 - 1000.0,
            stiffness: 50.0 + random(&mut seed) * 4000.0,
            damping_ratio: zeta,
            mass: 0.5 + random(&mut seed) * 2.0,
            rest_threshold: 0.001,
        };
        let dt = [1.0 / 60.0, 1.0 / 120.0, 1.0 / 144.0, 1.0 / 30.0][case % 4];
        let (x, v) = reference_step(&solver, dt);
        let target = solver.target;
        if !solver.step(dt) {
            continue;
        }
        moving += 1;
        let want_x = f64::from(target + x as f32);
        let want_v = f64::from(v as f32);
        assert!(
            (f64::from(solver.position) - want_x).abs() <= 1e-9,
            "case {case}: position {} vs {want_x}",
            solver.position
        );
        assert!(
            (f64::from(solver.velocity) - want_v).abs() <= 1e-9 * want_v.abs().max(1.0),
            "case {case}: velocity {} vs {want_v}",
            solver.velocity
        );
    }
    assert!(moving > 900, "only {moving} cases were still moving");
}

/// One step of 1/30 s is two steps of 1/60 s (up to the `f32` state kept
/// between the two).
#[test]
fn spring_one_long_step_equals_two_short_ones() {
    let mut seed = 7u32;
    for case in 0..200 {
        let mut one = SpringSolver {
            position: random(&mut seed) * 100.0,
            target: random(&mut seed) * 100.0,
            velocity: random(&mut seed) * 400.0 - 200.0,
            stiffness: 100.0 + random(&mut seed) * 3000.0,
            damping_ratio: 0.1 + random(&mut seed) * 2.0,
            mass: 1.0,
            rest_threshold: 1e-6,
        };
        let mut two = one;
        let a = one.step(1.0 / 30.0);
        two.step(1.0 / 60.0);
        let b = two.step(1.0 / 60.0);
        assert_eq!(a, b, "case {case}");
        assert!(
            (one.position - two.position).abs() <= 2e-4,
            "case {case}: {} vs {}",
            one.position,
            two.position
        );
        assert!(
            (one.velocity - two.velocity).abs() <= 2e-2,
            "case {case}: {} vs {}",
            one.velocity,
            two.velocity
        );
    }
}

// ---- 3. stagger from the edges with nothing to spread ---------------------

#[test]
fn stagger_from_edges_with_equal_distances_has_no_delay() {
    let edges = Stagger::amount(1.0).with_from(StaggerFrom::Edges);
    assert_eq!(edges.delays(0), Vec::<f32>::new());
    assert_eq!(edges.delays(1), vec![0.0]);
    assert_eq!(edges.delays(2), vec![0.0, 0.0]);
    assert_eq!(edges.delays(3), vec![0.0, 1.0, 0.0]);
    assert_eq!(edges.delays(4), vec![0.0, 1.0, 1.0, 0.0]);
    let eased = edges.clone().with_ease(Ease::quad_in());
    assert_eq!(eased.delays(1), vec![0.0]);
    assert_eq!(eased.delays(2), vec![0.0, 0.0]);
    let each = Stagger::each(0.1).with_from(StaggerFrom::Edges);
    assert_eq!(each.delays(1), vec![0.0]);
    assert_eq!(each.delays(2), vec![0.0, 0.0]);
    // The other origins already gave no delay to a single item.
    for from in [
        StaggerFrom::Start,
        StaggerFrom::End,
        StaggerFrom::Center,
        StaggerFrom::Random(3),
        StaggerFrom::Index(0),
    ] {
        assert_eq!(Stagger::amount(1.0).with_from(from).delays(1), vec![0.0]);
        assert_eq!(
            Stagger::amount(1.0).with_from(from).delays(0),
            Vec::<f32>::new()
        );
    }
}

// ---- 4. reduced motion reaches the children of a timeline -----------------

fn sink() -> (Rc<Cell<f32>>, impl FnMut(&f32) + 'static) {
    let cell = Rc::new(Cell::new(f32::NAN));
    let write = cell.clone();
    (cell, move |v: &f32| write.set(*v))
}

#[test]
fn timeline_reduced_motion_makes_its_children_linear() {
    for reduce_first in [false, true] {
        let (a, a_sink) = sink();
        let (b, b_sink) = sink();
        let (c, c_sink) = sink();
        let mut timeline = Timeline::new();
        if reduce_first {
            timeline.set_reduced_motion(true);
        }
        timeline.add(
            Tween::from_to(0.0f32, 100.0)
                .with_duration(1.0)
                .with_ease(Ease::emphasized())
                .with_target(a_sink),
            At::Start,
        );
        timeline.add(
            Tween::from_to(0.0f32, 200.0)
                .with_duration(1.0)
                .with_ease(Ease::emphasized())
                .with_target(b_sink),
            At::Start,
        );
        // A nested timeline passes it on to its own children.
        let nested = Timeline::new().with(
            Tween::from_to(0.0f32, 400.0)
                .with_duration(1.0)
                .with_ease(Ease::emphasized())
                .with_target(c_sink),
            At::Start,
        );
        timeline.add(nested, At::Start);
        if !reduce_first {
            timeline.set_reduced_motion(true);
        }
        // A quarter of the 0.15 s fade is a quarter of the timeline.
        assert!(timeline.tick(0.15 / 4.0));
        assert!((timeline.time() - 0.25).abs() < 1e-4, "{}", timeline.time());
        assert!(
            (a.get() - 25.0).abs() < 1e-2,
            "first {} (linear 25)",
            a.get()
        );
        assert!(
            (b.get() - 50.0).abs() < 1e-2,
            "second {} (linear 50)",
            b.get()
        );
        assert!(
            (c.get() - 100.0).abs() < 1e-2,
            "nested {} (linear 100)",
            c.get()
        );
        // Turning it off gives the children their curves back.
        timeline.set_reduced_motion(false);
        timeline.seek(0.5);
        let eased = Ease::emphasized().sample(0.5) * 100.0;
        assert!((a.get() - eased).abs() < 1e-2, "{} vs {eased}", a.get());
    }
}

/// The children keep their own timing: a repeating child still ends where its
/// repeats end, so what follows it starts from the same state.
#[test]
fn timeline_reduced_motion_keeps_the_end_state_of_its_children() {
    let (a, a_sink) = sink();
    let mut timeline = Timeline::new()
        .with(
            Tween::from_to(0.0f32, 100.0)
                .with_duration(0.5)
                .with_repeat(1)
                .with_yoyo(true)
                .with_target(a_sink),
            At::Start,
        )
        .with_reduced_motion(true);
    assert_eq!(timeline.duration(), 1.0);
    while timeline.tick(1.0 / 60.0) {}
    assert_eq!(a.get(), 0.0);
}

// ---- 5. ripple: invalid steps and holding ---------------------------------

#[test]
fn ripple_ignores_invalid_steps_and_rests_while_holding() {
    let mut ripple = RippleState::default();
    assert!(!ripple.update(0.016));
    ripple.start_press(20.0, 20.0, 100.0, 50.0);
    assert!(ripple.update(0.05));
    let expanding = ripple;
    for dt in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.1, 0.0] {
        assert!(ripple.update(dt), "still expanding after dt {dt}");
        assert_eq!(ripple, expanding, "dt {dt} changed the ripple");
    }
    // Reaching the full radius: nothing moves until the release.
    assert!(!ripple.update(0.3));
    assert_eq!(ripple.phase, RipplePhase::Holding);
    assert_eq!(ripple.current_radius, ripple.max_radius);
    let holding = ripple;
    assert!(!ripple.update(0.016), "holding asks for no frames");
    assert_eq!(ripple, holding);
    ripple.release();
    assert!(ripple.update(0.05));
    let fading = ripple;
    for dt in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.1, 0.0] {
        assert!(ripple.update(dt), "still fading after dt {dt}");
        assert_eq!(ripple, fading, "dt {dt} changed the ripple");
    }
    let mut frames = 0;
    while ripple.update(0.05) {
        frames += 1;
        assert!(frames < 10, "the fade never ended");
    }
    assert_eq!(ripple.phase, RipplePhase::Idle);
    assert_eq!(ripple.opacity, 0.0);
}

// ---- 6. easing curves start at 0 and end at 1, exactly --------------------

fn zero_to_one_eases() -> Vec<(String, Ease)> {
    let mut all: Vec<(String, Ease)> = Vec::new();
    let mut add = |name: &str, ease: Ease| all.push((name.to_owned(), ease));
    add("linear", Ease::linear());
    add("quad_in", Ease::quad_in());
    add("quad_out", Ease::quad_out());
    add("quad_in_out", Ease::quad_in_out());
    add("cubic_in", Ease::cubic_in());
    add("cubic_out", Ease::cubic_out());
    add("cubic_in_out", Ease::cubic_in_out());
    add("quart_in", Ease::quart_in());
    add("quart_out", Ease::quart_out());
    add("quart_in_out", Ease::quart_in_out());
    add("quint_in", Ease::quint_in());
    add("quint_out", Ease::quint_out());
    add("quint_in_out", Ease::quint_in_out());
    add("sine_in", Ease::sine_in());
    add("sine_out", Ease::sine_out());
    add("sine_in_out", Ease::sine_in_out());
    add("expo_in", Ease::expo_in());
    add("expo_out", Ease::expo_out());
    add("expo_in_out", Ease::expo_in_out());
    add("circ_in", Ease::circ_in());
    add("circ_out", Ease::circ_out());
    add("circ_in_out", Ease::circ_in_out());
    add("back_in", Ease::back_in());
    add("back_out", Ease::back_out());
    add("back_in_out", Ease::back_in_out());
    add("elastic_in", Ease::elastic_in());
    add("elastic_out", Ease::elastic_out());
    add("elastic_in_out", Ease::elastic_in_out());
    add("bounce_in", Ease::bounce_in());
    add("bounce_out", Ease::bounce_out());
    add("bounce_in_out", Ease::bounce_in_out());
    add("emphasized", Ease::emphasized());
    add("emphasized_decelerate", Ease::emphasized_decelerate());
    add("emphasized_accelerate", Ease::emphasized_accelerate());
    add("standard", Ease::standard());
    add("standard_decelerate", Ease::standard_decelerate());
    add("standard_accelerate", Ease::standard_accelerate());
    for mode in [EaseMode::In, EaseMode::Out, EaseMode::InOut] {
        for overshoot in [0.3, 1.70158, 3.3, 7.7] {
            add(
                &format!("back_with {mode:?} {overshoot}"),
                Ease::back_with(mode, overshoot),
            );
        }
        for (amplitude, period) in [(1.0, 0.3), (1.7, 0.4), (2.5, 0.13), (1.0, 0.77)] {
            add(
                &format!("elastic_with {mode:?} {amplitude} {period}"),
                Ease::elastic_with(mode, amplitude, period),
            );
        }
    }
    add("cubic_bezier", Ease::cubic_bezier(0.68, -0.6, 0.32, 1.6));
    add("cubic_bezier odd", Ease::cubic_bezier(0.1, 7.3, 0.9, -3.1));
    add(
        "from CubicBezier",
        Ease::from(CubicBezier::new(0.3, 0.3, 0.7, 0.7)),
    );
    add("steps", Ease::steps(4));
    add("steps none", Ease::steps_with(3, StepPosition::JumpNone));
    add("piecewise", Ease::piecewise_linear([0.0, 0.3, 1.0]));
    add("from_path", Ease::from_path("M0,0 C0.2,0 0,1 1,1").unwrap());
    add(
        "jitter",
        Ease::jitter(Ease::quad_out(), 0.5, 7, JitterTaper::None, false, 3),
    );
    for (ratio, power) in [(0.7, 0.7), (0.3, 0.9), (0.9, 0.1), (1.0, 0.5), (0.0, 1.0)] {
        add(
            &format!("slow_middle {ratio} {power}"),
            Ease::slow_middle(ratio, power),
        );
    }
    for (start, end) in [
        (1.0, 10.0),
        (0.3, 7.0),
        (7.0, 0.3),
        (3.0, 3.3),
        (0.1, 1000.0),
    ] {
        add(
            &format!("exponential_scale {start} {end}"),
            Ease::exponential_scale(start, end, Ease::linear()),
        );
        add(
            &format!("exponential_scale {start} {end} eased"),
            Ease::exponential_scale(start, end, Ease::back_out()),
        );
    }
    add("tuned_bounce", Ease::tuned_bounce(0.7, false));
    for preset in PRESETS {
        add(&format!("spring {preset:?}"), Ease::spring(preset));
    }
    all
}

#[test]
fn every_ease_starts_at_zero_and_ends_at_one_exactly() {
    let mut off = Vec::new();
    for (name, ease) in zero_to_one_eases() {
        let (start, end) = (ease.sample(0.0), ease.sample(1.0));
        if start != 0.0 || end != 1.0 {
            off.push(format!(
                "{name}: {start:e} .. {end:e} (1 - end = {:e})",
                1.0 - end
            ));
        }
    }
    assert!(
        off.is_empty(),
        "{} curves miss an end:\n{}",
        off.len(),
        off.join("\n")
    );
}

/// The exact ends do not open a step next to them.
#[test]
fn ease_ends_are_continuous() {
    for (name, ease) in zero_to_one_eases() {
        if name.starts_with("steps") {
            continue;
        }
        let near_start = ease.sample(1e-6);
        let near_end = ease.sample(1.0 - 1e-6);
        assert!(
            near_start.abs() < 2e-3,
            "{name}: {near_start} right after the start"
        );
        assert!(
            (near_end - 1.0).abs() < 2e-3,
            "{name}: {near_end} right before the end"
        );
    }
}

/// A tween lands on its exact end value with every curve.
#[test]
fn tween_ends_on_its_exact_value_with_every_ease() {
    for (name, ease) in zero_to_one_eases() {
        let mut tween = Tween::to(0.1f32, 0.7).with_duration(0.2).with_ease(ease);
        while tween.tick(1.0 / 60.0) {}
        assert_eq!(*tween.value(), 0.7, "{name}");
    }
}

// ---- 7. restart after a repeat refresh ------------------------------------

#[test]
fn tween_restart_replays_the_original_path_after_a_refresh() {
    for yoyo in [false, true] {
        let mut tween = Tween::to(0.0f32, 10.0)
            .with_duration(1.0)
            .with_ease(Ease::linear())
            .with_repeat(2)
            .with_yoyo(yoyo)
            .with_repeat_refresh(|from| from + 10.0);
        let mut first = Vec::new();
        for _ in 0..12 {
            tween.tick(0.25);
            first.push(*tween.value());
        }
        assert!(!tween.is_active());
        tween.restart();
        assert_eq!(
            *tween.value(),
            0.0,
            "yoyo {yoyo}: restart shows the original start"
        );
        let mut second = Vec::new();
        for _ in 0..12 {
            tween.tick(0.25);
            second.push(*tween.value());
        }
        assert_eq!(
            first, second,
            "yoyo {yoyo}: the replay follows the first run"
        );
        // Also when the playhead is already at its start.
        tween.seek(0.0);
        tween.restart();
        assert_eq!(*tween.value(), 0.0, "yoyo {yoyo}");
        tween.tick(0.5);
        assert_eq!(*tween.value(), 5.0, "yoyo {yoyo}");
    }
}

// ---- 9. Bezier: control points that are not numbers -----------------------

#[test]
fn bezier_y_control_points_that_are_not_finite_give_finite_values() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for curve in [
            CubicBezier::new(0.2, bad, 0.0, 1.0),
            CubicBezier::new(0.2, 0.0, 0.0, bad),
            CubicBezier::new(0.2, bad, 0.0, bad),
            CubicBezier::new(bad, bad, bad, bad),
        ] {
            for i in 0..=20 {
                let x = i as f32 / 20.0;
                let y = curve.evaluate(x);
                assert!(y.is_finite(), "{curve:?} at {x}: {y}");
            }
            assert_eq!(curve.evaluate(0.0), 0.0, "{curve:?}");
            assert_eq!(curve.evaluate(1.0), 1.0, "{curve:?}");
            let ease = Ease::from(curve);
            assert!(ease.sample(0.5).is_finite());
        }
    }
}

// ---- 10. a timeline only visits the children around its playhead ----------

struct Counted {
    seconds: f64,
    time: Rc<Cell<f64>>,
    calls: Rc<Cell<u32>>,
}

impl Playable for Counted {
    fn tick(&mut self, _dt: f32) -> bool {
        false
    }
    fn is_active(&self) -> bool {
        false
    }
    fn delay(&self) -> f64 {
        0.0
    }
    fn total_seconds(&self) -> f64 {
        self.seconds
    }
    fn speed(&self) -> f64 {
        1.0
    }
    fn is_held(&self) -> bool {
        false
    }
    fn render_at(&mut self, time: f64, _events: bool) {
        self.calls.set(self.calls.get() + 1);
        self.time.set(time.clamp(0.0, self.seconds));
    }
    fn apply_defaults(&mut self, _defaults: &TimelineDefaults) {}
    fn kill_all(&mut self) {}
    fn revert_all(&mut self) {}
}

/// 200 children of 0.1 s, one starting every 0.05 s: a frame touches the few
/// around the playhead, not all 200, and every child is still where the
/// playhead puts it after seeks, reverses and repeats.
#[test]
fn timeline_renders_only_the_children_around_the_playhead() {
    const COUNT: usize = 200;
    let calls = Rc::new(Cell::new(0u32));
    let mut times = Vec::new();
    let mut timeline = Timeline::new().with_repeat(1).with_yoyo(true);
    for index in 0..COUNT {
        let time = Rc::new(Cell::new(0.0f64));
        times.push(time.clone());
        timeline.add(
            Counted {
                seconds: 0.1,
                time,
                calls: calls.clone(),
            },
            index as f32 * 0.05,
        );
    }
    let check = |timeline: &Timeline, what: &str| {
        let local = f64::from(timeline.time());
        for (index, time) in times.iter().enumerate() {
            let start = f64::from(index as f32 * 0.05);
            let want = (local - start).clamp(0.0, 0.1);
            assert!(
                (time.get() - want).abs() < 1e-5,
                "{what}: child {index} at {} with the playhead at {local} (want {want})",
                time.get()
            );
        }
    };
    let mut worst = 0;
    let mut frames = 0;
    while timeline.tick(1.0 / 60.0) {
        frames += 1;
        if frames % 97 == 0 {
            check(&timeline, "playing");
        }
        // The frame that turns around at the end of the first iteration
        // visits everything; the others do not.
        let on_frame = calls.replace(0);
        if (timeline.total_time() - timeline.duration()).abs() > 0.05 {
            worst = worst.max(on_frame);
        }
    }
    check(&timeline, "at the end");
    assert!(frames > 1000, "{frames} frames");
    assert!(worst <= 8, "a frame rendered {worst} of {COUNT} children");
    // Jumps in both directions, and playing backwards.
    let mut seed = 5u32;
    for _ in 0..200 {
        let to = random(&mut seed) * timeline.total_duration();
        timeline.seek(to);
        check(&timeline, "after a seek");
    }
    timeline.seek(7.0);
    timeline.reverse();
    calls.set(0);
    for _ in 0..30 {
        timeline.tick(1.0 / 60.0);
    }
    check(&timeline, "playing backwards");
    assert!(
        calls.get() <= 30 * 8,
        "{} calls in 30 frames backwards",
        calls.get()
    );
    timeline.restart();
    check(&timeline, "after a restart");
}

/// A timeline of tweens, instant sets, callbacks and a nested timeline, driven
/// by random ticks, seeks, reverses and restarts: every value and every
/// callback, in order. The log of this run was compared before and after the
/// children window went in (same length and digest, printed with
/// `--nocapture`); here every tween is checked against where the playhead is.
#[test]
fn timeline_window_keeps_every_value_and_callback() {
    use std::cell::RefCell;
    let log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let note = |text: String| {
        let log = log.clone();
        move || log.borrow_mut().push(text.clone())
    };
    let mut seed = 11u32;
    let mut timeline = Timeline::new().with_repeat(2).with_yoyo(true);
    // (start, duration, speed, value)
    let mut placed: Vec<(f32, f32, f32, Rc<Cell<f32>>)> = Vec::new();
    for index in 0..60 {
        let start = (random(&mut seed) * 40.0).floor() * 0.125;
        let duration = 0.125 + (random(&mut seed) * 8.0).floor() * 0.125;
        let speed = [1.0, 2.0, 0.5][index % 3];
        let value = Rc::new(Cell::new(0.0f32));
        let write = value.clone();
        let updates = log.clone();
        timeline.add(
            Tween::from_to(0.0f32, 1.0)
                .with_duration(duration)
                .with_time_scale(speed)
                .with_ease(Ease::linear())
                .with_target(move |v| write.set(*v))
                .with_on_start(note(format!("start {index}")))
                .with_on_complete(note(format!("complete {index}")))
                .with_on_reverse_complete(note(format!("back {index}")))
                .with_on_update(move |v| updates.borrow_mut().push(format!("{index}={v:.4}"))),
            start,
        );
        placed.push((start, duration, speed, value));
        if index % 7 == 0 {
            timeline.add_callback(note(format!("callback {index}")), start + 0.0625);
            let set = log.clone();
            timeline.add(
                Tween::set(0.0f32, 1.0).with_target(move |v| {
                    set.borrow_mut().push(format!("set {index} {v}"));
                }),
                start,
            );
        }
        if index % 11 == 0 {
            let nested = Timeline::new()
                .with(
                    Tween::from_to(0.0f32, 1.0)
                        .with_duration(0.25)
                        .with_on_complete(note(format!("nested a {index}"))),
                    At::Start,
                )
                .with(
                    Tween::from_to(0.0f32, 1.0)
                        .with_duration(0.25)
                        .with_on_start(note(format!("nested b {index}"))),
                    At::End,
                )
                .with_repeat(1)
                .with_on_repeat(note(format!("nested repeat {index}")));
            timeline.add(nested, start);
        }
    }
    let check = |timeline: &Timeline, what: &str| {
        let local = timeline.time();
        for (index, (start, duration, speed, value)) in placed.iter().enumerate() {
            let want = ((local - start) * speed / duration).clamp(0.0, 1.0);
            assert!(
                (value.get() - want).abs() < 1e-3,
                "{what}: tween {index} at {} with the playhead at {local} (want {want})",
                value.get()
            );
        }
    };
    let total = timeline.total_duration();
    for step in 0..3000 {
        match (random(&mut seed) * 40.0) as u32 {
            0 => timeline.seek(random(&mut seed) * total),
            1 => timeline.reverse(),
            2 => timeline.play(),
            3 if step % 5 == 0 => timeline.restart(),
            4 => timeline.set_progress(random(&mut seed)),
            5 => timeline.tween_to(random(&mut seed) * total, 0.1, Ease::linear()),
            6 => {
                timeline.tick(random(&mut seed) * 3.0);
            }
            _ => {
                timeline.tick(random(&mut seed) * 0.05);
            }
        }
        log.borrow_mut()
            .push(format!("@{:.4}", timeline.total_time()));
        check(&timeline, "fuzz");
    }
    let log = log.borrow();
    let digest = log
        .iter()
        .flat_map(|line| line.bytes())
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3)
        });
    println!(
        "timeline fuzz log: {} lines, digest {digest:016x}",
        log.len()
    );
    assert!(log.len() > 20_000, "{} lines", log.len());
}

/// `CubicBezier::evaluate` as it was before the fix (x control points clamped on
/// every use, y control points as given).
fn bezier_before_r49(c: &CubicBezier, x: f32) -> f32 {
    let (x1, x2) = (c.x1.clamp(0.0, 1.0), c.x2.clamp(0.0, 1.0));
    let curve_x = |t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * x1 + 3.0 * u * t * t * x2 + t * t * t
    };
    let curve_y = |t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * c.y1 + 3.0 * u * t * t * c.y2 + t * t * t
    };
    let slope_x = |t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * x1 + 6.0 * u * t * (x2 - x1) + 3.0 * t * t * (1.0 - x2)
    };
    let x = x.clamp(0.0, 1.0);
    if x <= 0.0 || x >= 1.0 {
        return curve_y(x);
    }
    let mut t = x;
    for _ in 0..8 {
        let err = curve_x(t) - x;
        if err.abs() < 1e-6 {
            return curve_y(t);
        }
        let dx = slope_x(t);
        if dx.abs() < 1e-6 {
            break;
        }
        t = (t - err / dx).clamp(0.0, 1.0);
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    t = x;
    for _ in 0..32 {
        let err = curve_x(t) - x;
        if err.abs() < 1e-6 {
            break;
        }
        if err < 0.0 {
            lo = t;
        } else {
            hi = t;
        }
        t = 0.5 * (lo + hi);
    }
    curve_y(t)
}

/// The curves of `tests/motion_bench_motion.rs`: the Material ones, a few
/// hard ones and 200 random ones.
fn bezier_curves() -> Vec<CubicBezier> {
    let mut curves = vec![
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
    let mut seed = 12345u32;
    for _ in 0..200 {
        let (a, b, c, d) = (
            random(&mut seed),
            random(&mut seed),
            random(&mut seed),
            random(&mut seed),
        );
        curves.push(CubicBezier::new(a, b * 2.0 - 0.5, c, d * 2.0 - 0.5));
    }
    curves
}

/// With finite control points the curve gives what it gave before the fix.
#[test]
fn bezier_values_are_the_ones_from_before() {
    let mut worst = 0.0f32;
    for curve in bezier_curves() {
        for i in 0..=2000 {
            let x = i as f32 / 2000.0;
            let (now, before) = (curve.evaluate(x), bezier_before_r49(&curve, x));
            worst = worst.max((now - before).abs());
            assert!(
                (now - before).abs() <= 1e-6,
                "{curve:?} at {x}: {now} vs {before} before"
            );
        }
    }
    println!("bezier: largest difference from before {worst:e}");
}
