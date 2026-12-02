//! Reference values for the easing curves: the published Penner formulas and
//! the CSS `linear()` algorithm, sampled at 0, 0.25, 0.5, 0.75 and 1.
// Property tests: proptest does not build for wasm32.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::approx_constant
)]

use md3_design::motion::{
    CubicBezier, Ease, EaseCurve, JitterTaper, SpringPreset, StepPosition, WiggleShape,
};
use proptest::prelude::*;

const TOL: f32 = 2e-4;
const TIMES: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

fn close(name: &str, got: f32, want: f32) {
    assert!((got - want).abs() < TOL, "{name}: got {got}, want {want}");
}

#[rustfmt::skip]
fn table() -> Vec<(&'static str, Ease, [f32; 5])> {
    vec![
        ("quad_in", Ease::quad_in(), [0.0, 0.0625, 0.25, 0.5625, 1.0]),
        ("quad_out", Ease::quad_out(), [0.0, 0.4375, 0.75, 0.9375, 1.0]),
        ("quad_in_out", Ease::quad_in_out(), [0.0, 0.125, 0.5, 0.875, 1.0]),
        ("cubic_in", Ease::cubic_in(), [0.0, 0.015625, 0.125, 0.421875, 1.0]),
        ("cubic_out", Ease::cubic_out(), [0.0, 0.578125, 0.875, 0.984375, 1.0]),
        ("cubic_in_out", Ease::cubic_in_out(), [0.0, 0.0625, 0.5, 0.9375, 1.0]),
        ("quart_in", Ease::quart_in(), [0.0, 0.003906, 0.0625, 0.316406, 1.0]),
        ("quart_out", Ease::quart_out(), [0.0, 0.683594, 0.9375, 0.996094, 1.0]),
        ("quart_in_out", Ease::quart_in_out(), [0.0, 0.03125, 0.5, 0.96875, 1.0]),
        ("quint_in", Ease::quint_in(), [0.0, 0.000977, 0.03125, 0.237305, 1.0]),
        ("quint_out", Ease::quint_out(), [0.0, 0.762695, 0.96875, 0.999023, 1.0]),
        ("quint_in_out", Ease::quint_in_out(), [0.0, 0.015625, 0.5, 0.984375, 1.0]),
        ("sine_in", Ease::sine_in(), [0.0, 0.07612, 0.292893, 0.617317, 1.0]),
        ("sine_out", Ease::sine_out(), [0.0, 0.382683, 0.707107, 0.92388, 1.0]),
        ("sine_in_out", Ease::sine_in_out(), [0.0, 0.146447, 0.5, 0.853553, 1.0]),
        ("expo_in", Ease::expo_in(), [0.0, 0.005524, 0.03125, 0.176777, 1.0]),
        ("expo_out", Ease::expo_out(), [0.0, 0.823223, 0.96875, 0.994476, 1.0]),
        ("expo_in_out", Ease::expo_in_out(), [0.0, 0.015625, 0.5, 0.984375, 1.0]),
        ("circ_in", Ease::circ_in(), [0.0, 0.031754, 0.133975, 0.338562, 1.0]),
        ("circ_out", Ease::circ_out(), [0.0, 0.661438, 0.866025, 0.968246, 1.0]),
        ("circ_in_out", Ease::circ_in_out(), [0.0, 0.066987, 0.5, 0.933013, 1.0]),
        ("back_in", Ease::back_in(), [0.0, -0.064137, -0.087697, 0.18259, 1.0]),
        ("back_out", Ease::back_out(), [0.0, 0.81741, 1.087697, 1.064137, 1.0]),
        ("back_in_out", Ease::back_in_out(), [0.0, -0.043849, 0.5, 1.043849, 1.0]),
        ("elastic_in", Ease::elastic_in(), [0.0, -0.005524, -0.015625, 0.088388, 1.0]),
        ("elastic_out", Ease::elastic_out(), [0.0, 0.911612, 1.015625, 1.005524, 1.0]),
        ("elastic_in_out", Ease::elastic_in_out(), [0.0, 0.011969, 0.5, 0.988031, 1.0]),
        ("bounce_in", Ease::bounce_in(), [0.0, 0.027344, 0.234375, 0.527344, 1.0]),
        ("bounce_out", Ease::bounce_out(), [0.0, 0.472656, 0.765625, 0.972656, 1.0]),
        ("bounce_in_out", Ease::bounce_in_out(), [0.0, 0.117188, 0.5, 0.882812, 1.0]),
    ]
}

#[test]
fn classic_curves_match_the_published_formulas() {
    for (name, ease, want) in table() {
        for (t, w) in TIMES.iter().zip(want) {
            close(name, ease.sample(*t), w);
        }
    }
}

#[test]
fn steps_follow_css_jump_terms() {
    let end = Ease::steps(4);
    for (t, w) in [
        (0.0, 0.0),
        (0.2, 0.0),
        (0.25, 0.25),
        (0.99, 0.75),
        (1.0, 1.0),
    ] {
        close("end", end.sample(t), w);
    }
    let start = Ease::steps_with(4, StepPosition::JumpStart);
    for (t, w) in [(0.0, 0.25), (0.2, 0.25), (0.25, 0.5), (1.0, 1.0)] {
        close("start", start.sample(t), w);
    }
    let none = Ease::steps_with(5, StepPosition::JumpNone);
    for (t, w) in [(0.0, 0.0), (0.2, 0.25), (0.5, 0.5), (1.0, 1.0)] {
        close("none", none.sample(t), w);
    }
    let both = Ease::steps_with(3, StepPosition::JumpBoth);
    for (t, w) in [(0.0, 0.25), (0.34, 0.5), (0.67, 0.75), (1.0, 1.0)] {
        close("both", both.sample(t), w);
    }
}

#[test]
fn piecewise_linear_matches_css() {
    let plain = Ease::piecewise_linear([0.0, 0.25, 1.0]);
    for (t, w) in [(0.25, 0.125), (0.5, 0.25), (0.75, 0.625), (1.0, 1.0)] {
        close("plain", plain.sample(t), w);
    }
    let placed = Ease::piecewise_linear_at([(0.0, None), (0.25, Some(0.75)), (1.0, None)]);
    close("placed", placed.sample(0.375), 0.125);
    // Two stops at one input are a jump: the later one wins from there on.
    let jump =
        Ease::piecewise_linear_at([(0.0, None), (0.0, Some(0.5)), (1.0, Some(0.5)), (1.0, None)]);
    close("jump", jump.sample(0.25), 0.0);
    close("jump", jump.sample(0.5), 1.0);
    // An input lower than an earlier one is raised to it.
    let raised = Ease::piecewise_linear_at([
        (0.0, None),
        (1.0, Some(0.25)),
        (0.5, Some(0.1)),
        (1.0, None),
    ]);
    close("raised", raised.sample(0.6), 0.733_333);
}

#[test]
fn from_path_reads_a_unit_square_path() {
    let line = Ease::from_path("M0,0 L0.5,0.25 L1,1").unwrap();
    close("line", line.sample(0.25), 0.125);
    close("line", line.sample(0.75), 0.625);
    let bezier = CubicBezier::new(0.25, 0.1, 0.25, 1.0);
    let path = Ease::from_path("M0 0 C0.25 0.1 0.25 1 1 1").unwrap();
    for t in [0.1, 0.25, 0.5, 0.75, 0.9] {
        assert!((path.sample(t) - bezier.evaluate(t)).abs() < 2e-3, "{t}");
    }
    let relative = Ease::from_path("m0,0 l0.5,0.25 l0.5,0.75").unwrap();
    close("relative", relative.sample(0.75), 0.625);
    assert!(Ease::from_path("").is_err());
    assert!(Ease::from_path("M0,0 X1,1").is_err());
    assert!(Ease::from_path("M0,0 L0,1").is_err());
}

#[test]
fn slow_middle_is_flat_in_the_middle_and_pinned_at_the_ends() {
    let ease = Ease::slow_middle(0.7, 0.7);
    close("start", ease.sample(0.0), 0.0);
    close("end", ease.sample(1.0), 1.0);
    // Inside the linear band: t + (0.5 - t) * power.
    close("mid", ease.sample(0.5), 0.5);
    close("band", ease.sample(0.3), 0.44);
    close("band", ease.sample(0.7), 0.56);
}

#[test]
fn exponential_scale_compensates_a_scale_tween() {
    let ease = Ease::exponential_scale(1.0, 4.0, Ease::linear());
    close("start", ease.sample(0.0), 0.0);
    close("end", ease.sample(1.0), 1.0);
    // Scale at t is start * (end / start)^t: halfway is 2, a third of the way.
    close("mid", ease.sample(0.5), 1.0 / 3.0);
    let degenerate = Ease::exponential_scale(0.0, 4.0, Ease::linear());
    close("fallback", degenerate.sample(0.5), 0.5);
}

#[test]
fn jitter_is_deterministic_and_pinned_at_the_ends() {
    let a = Ease::jitter(Ease::linear(), 1.0, 20, JitterTaper::None, true, 7);
    let b = Ease::jitter(Ease::linear(), 1.0, 20, JitterTaper::None, true, 7);
    let other = Ease::jitter(Ease::linear(), 1.0, 20, JitterTaper::None, true, 8);
    close("start", a.sample(0.0), 0.0);
    close("end", a.sample(1.0), 1.0);
    let mut differs = false;
    let mut off_line = false;
    for i in 0..=100 {
        let t = i as f32 / 100.0;
        assert_eq!(a.sample(t), b.sample(t));
        assert!((0.0..=1.0).contains(&a.sample(t)));
        differs |= a.sample(t) != other.sample(t);
        off_line |= (a.sample(t) - t).abs() > 0.02;
    }
    assert!(differs && off_line);
    // Tapering to the end leaves the end of the curve on the template.
    let tapered = Ease::jitter(Ease::linear(), 1.0, 40, JitterTaper::Out, false, 3);
    assert!((tapered.sample(0.98) - 0.98).abs() < 0.03);
}

#[test]
fn wiggle_starts_and_ends_at_zero_and_crosses_it() {
    for shape in [
        WiggleShape::Decay,
        WiggleShape::InOut,
        WiggleShape::Anticipate,
        WiggleShape::Uniform,
        WiggleShape::Random(5),
    ] {
        let ease = Ease::wiggle(6, shape);
        close("start", ease.sample(0.0), 0.0);
        close("end", ease.sample(1.0), 0.0);
        let samples: Vec<f32> = (0..=400).map(|i| ease.sample(i as f32 / 400.0)).collect();
        assert!(samples.iter().any(|v| *v > 0.05), "{shape:?}");
        assert!(samples.iter().any(|v| *v < -0.05), "{shape:?}");
        assert!(samples.iter().all(|v| v.abs() <= 1.0 + 1e-3), "{shape:?}");
    }
}

#[test]
fn tuned_bounce_lands_on_one_and_stronger_bounces_rebound_higher() {
    let weak = Ease::tuned_bounce(0.3, false);
    let strong = Ease::tuned_bounce(0.8, false);
    for ease in [&weak, &strong] {
        close("start", ease.sample(0.0), 0.0);
        close("end", ease.sample(1.0), 1.0);
        assert!((0..=200).all(|i| ease.sample(i as f32 / 200.0) <= 1.0 + 1e-4));
    }
    let dip = |e: &Ease| {
        let first_hit = (0..=2000)
            .find(|i| e.sample(*i as f32 / 2000.0) > 0.999)
            .unwrap();
        (first_hit..=2000)
            .map(|i| e.sample(i as f32 / 2000.0))
            .fold(1.0f32, f32::min)
    };
    assert!(dip(&strong) < dip(&weak));
    let returning = Ease::tuned_bounce(0.7, true);
    close("end at start", returning.sample(1.0), 0.0);
}

#[test]
fn material_curves_and_springs_are_available() {
    close(
        "emphasized",
        Ease::emphasized().sample(0.3),
        CubicBezier::emphasized().evaluate(0.3),
    );
    close(
        "standard_accelerate",
        Ease::standard_accelerate().sample(0.3),
        CubicBezier::standard_accelerate().evaluate(0.3),
    );
    let spring = Ease::spring(SpringPreset::FastSpatial);
    close("spring start", spring.sample(0.0), 0.0);
    close("spring end", spring.sample(1.0), 1.0);
    assert!(spring.sample(0.5) > 0.5);
}

#[test]
fn custom_curves_plug_in() {
    let squared = Ease::custom(|t: f32| t * t);
    close("closure", squared.sample(0.5), 0.25);
    let bezier = Ease::custom(CubicBezier::standard());
    close(
        "bezier",
        bezier.sample(0.3),
        CubicBezier::standard().evaluate(0.3),
    );
    fn takes(curve: &dyn EaseCurve) -> f32 {
        curve.sample(0.5)
    }
    close("trait object", takes(&Ease::linear()), 0.5);
}

proptest! {
    #[test]
    fn every_curve_is_total(t in proptest::num::f32::ANY) {
        for (name, ease, _) in table() {
            let v = ease.sample(t);
            prop_assert!(v.is_finite(), "{}", name);
        }
    }
}

#[test]
fn out_of_range_input_is_clamped() {
    for (name, ease, _) in table() {
        close(name, ease.sample(-3.0), 0.0);
        close(name, ease.sample(9.0), 1.0);
        close(name, ease.sample(f32::NAN), 0.0);
    }
}
