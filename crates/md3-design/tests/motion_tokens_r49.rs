//! The easing curves are the Material 3 tokens, as the official
//! token table has them (`MotionTokens`: `EasingEmphasized*`,
//! `EasingStandard*`).

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use md3_design::motion::CubicBezier;

#[test]
fn the_easing_curves_are_the_material3_tokens() {
    let tokens = [
        (
            "emphasized",
            CubicBezier::emphasized(),
            [0.2, 0.0, 0.0, 1.0],
        ),
        (
            "emphasized_decelerate",
            CubicBezier::emphasized_decelerate(),
            [0.05, 0.7, 0.1, 1.0],
        ),
        (
            "emphasized_accelerate",
            CubicBezier::emphasized_accelerate(),
            [0.3, 0.0, 0.8, 0.15],
        ),
        ("standard", CubicBezier::standard(), [0.2, 0.0, 0.0, 1.0]),
        (
            "standard_decelerate",
            CubicBezier::standard_decelerate(),
            [0.0, 0.0, 0.0, 1.0],
        ),
        (
            "standard_accelerate",
            CubicBezier::standard_accelerate(),
            [0.3, 0.0, 1.0, 1.0],
        ),
    ];
    for (name, curve, [x1, y1, x2, y2]) in tokens {
        assert_eq!(
            (curve.x1, curve.y1, curve.x2, curve.y2),
            (x1, y1, x2, y2),
            "{name}"
        );
    }
}
