//! Regression tests for spring physics.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;
use md3_design::motion::{SpringPreset, SpringSolver};

#[test]
fn critical_velocity_is_the_derivative_and_independent_of_frame_partition() {
    let mut one = SpringSolver::new(0.0, SpringPreset::FastEffects);
    one.set_target(1.0);
    let mut many = one;
    one.step(0.1);
    for _ in 0..12 {
        many.step(0.1 / 12.0);
    }
    assert!((one.position - many.position).abs() < 0.00001);
    assert!((one.velocity - many.velocity).abs() < 0.0001);
    let mut before = SpringSolver::new(0.0, SpringPreset::FastEffects);
    before.set_target(1.0);
    before.step(0.01);
    let mut after = before;
    after.step(0.00001);
    assert!(((after.position - before.position) / 0.00001 - before.velocity).abs() < 0.05);
}

#[test]
fn invalid_time_and_retarget_preserve_momentum() {
    let mut spring = SpringSolver::new(0.0, SpringPreset::DefaultSpatial);
    spring.set_target(1.0);
    spring.step(0.02);
    let moving = spring;
    for dt in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        spring.step(dt);
        assert_eq!(spring, moving);
    }
    spring.set_target(-1.0);
    assert_eq!(spring.position, moving.position);
    assert_eq!(spring.velocity, moving.velocity);
    spring.set_target(f32::NAN);
    assert_eq!(spring.target, -1.0);
    spring.mass = 0.0;
    assert!(!spring.step(0.01));
    assert!(spring.position.is_finite() && spring.velocity.is_finite());
    spring.mass = f32::MIN_POSITIVE;
    spring.stiffness = f32::MAX;
    spring.set_target(2.0);
    assert!(!spring.step(0.01));
    assert!(spring.position.is_finite() && spring.velocity.is_finite());
}

#[test]
fn refresh_rate_does_not_change_physical_trajectory() {
    for preset in [
        SpringPreset::FastEffects,
        SpringPreset::DefaultSpatial,
        SpringPreset::SlowEffects,
    ] {
        let mut reference = SpringSolver::new(0.0, preset);
        reference.set_target(10.0);
        reference.step(0.1);
        for hz in [30, 60, 120, 144] {
            let mut s = SpringSolver::new(0.0, preset);
            s.set_target(10.0);
            let steps = hz / 10;
            for _ in 0..steps {
                s.step(0.1 / steps as f32);
            }
            assert!((s.position - reference.position).abs() < 0.0001);
            assert!((s.velocity - reference.velocity).abs() < 0.001);
        }
    }
}

#[test]
fn stiff_light_spring_far_from_zero_settles_at_30_hz() {
    // Found by property_spring: at 567 an f32 position moves in steps of about
    // 6e-5, so a stiff, lightly damped spring at 30 Hz kept bouncing on the
    // rounding (the speed stayed above the threshold) and never rested.
    let mut spring = SpringSolver::new(0.0, SpringPreset::FastSpatial);
    spring.stiffness = 4048.718;
    spring.damping_ratio = 0.122_895_24;
    spring.set_target(567.324_46);
    let steps = (0..200_000).take_while(|_| spring.step(1.0 / 30.0)).count();
    assert!(steps < 200_000, "never settled");
    assert_eq!(spring.position, 567.324_46);
    assert_eq!(spring.velocity, 0.0);
}
