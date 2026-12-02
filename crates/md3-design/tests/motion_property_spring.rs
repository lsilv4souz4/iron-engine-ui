//! Property tests: spring physics settles exactly on the target in finite
//! steps, and never produces NaN or infinite values.
// Property tests: proptest does not build for wasm32.
#![cfg(not(target_arch = "wasm32"))]

use md3_design::motion::spring::{SpringPreset, SpringSolver};
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]

    fn spring_settles_on_target_with_finite_values(
        stiffness in 50.0f32..5000.0,
        damping_ratio in 0.05f32..2.0,
        start in -1000.0f32..1000.0,
        target in -1000.0f32..1000.0,
        dt in prop::sample::select(vec![1.0f32 / 240.0, 1.0 / 120.0, 1.0 / 60.0, 1.0 / 30.0]),
        preset in prop::sample::select(vec![
            SpringPreset::FastSpatial,
            SpringPreset::DefaultSpatial,
            SpringPreset::SlowSpatial,
            SpringPreset::FastEffects,
            SpringPreset::DefaultEffects,
            SpringPreset::SlowEffects,
        ]),
    ) {
        let mut spring = SpringSolver::new(start, preset);
        spring.stiffness = stiffness;
        spring.damping_ratio = damping_ratio;
        spring.set_target(target);

        // Finite steps: the spring must come to rest well before this cap.
        const MAX_STEPS: usize = 200_000;
        let mut settled = false;
        for _ in 0..MAX_STEPS {
            let active = spring.step(dt);
            prop_assert!(spring.position.is_finite(), "position {}", spring.position);
            prop_assert!(spring.velocity.is_finite(), "velocity {}", spring.velocity);
            if !active {
                settled = true;
                break;
            }
        }
        prop_assert!(settled, "did not settle: k={stiffness} zeta={damping_ratio} start={start} target={target} dt={dt}");
        prop_assert!(
            (spring.position - target).abs() <= 1e-3,
            "settled at {} instead of {target}", spring.position
        );
    }
}
