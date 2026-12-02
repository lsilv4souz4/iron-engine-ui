//! Property tests for the motion utilities and `Interpolate`.
// Property tests: proptest does not build for wasm32.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use md3_design::color::{Argb, Oklch};
use md3_design::motion::math::{
    clamp, distribute, inverse_lerp, lerp, ping_pong, pipe, remap, snap, snap_to_list, snap_within,
    wrap, SeededRandom,
};
use md3_design::motion::{Ease, Interpolate};
use md3_design::tokens::CornerRadius4;
use proptest::prelude::*;

fn finite() -> impl Strategy<Value = f32> {
    -1000.0f32..1000.0
}

proptest! {
    #[test]
    fn lerp_hits_both_ends_exactly(a in finite(), b in finite()) {
        prop_assert_eq!(lerp(a, b, 0.0), a);
        prop_assert_eq!(lerp(a, b, 1.0), b);
    }

    #[test]
    fn inverse_lerp_undoes_lerp(a in finite(), gap in 1.0f32..500.0, t in 0.0f32..1.0) {
        let b = a + gap;
        prop_assert!((inverse_lerp(a, b, lerp(a, b, t)) - t).abs() < 1e-2);
    }

    #[test]
    fn remap_round_trips(
        v in finite(),
        a in finite(),
        b in 1.0f32..100.0,
        c in finite(),
        d in 1.0f32..100.0,
    ) {
        let (in_end, out_end) = (a + b, c + d);
        let there = remap(v, a, in_end, c, out_end);
        let back = remap(there, c, out_end, a, in_end);
        prop_assert!((back - v).abs() < 0.5, "{} vs {}", back, v);
    }

    #[test]
    fn clamp_stays_inside(v in proptest::num::f32::ANY, a in finite(), b in finite()) {
        let got = clamp(v, a, b);
        prop_assert!(got >= a.min(b) && got <= a.max(b), "{}", got);
    }

    #[test]
    fn wrap_stays_inside_and_is_periodic(v in finite(), min in finite(), gap in 0.5f32..50.0) {
        let max = min + gap;
        let got = wrap(v, min, max);
        prop_assert!(got >= min && got < max, "{} in {}..{}", got, min, max);
        let shifted = wrap(v + gap, min, max);
        let distance = (got - shifted).abs();
        prop_assert!(distance < 1e-2 || (distance - gap).abs() < 1e-2);
    }

    #[test]
    fn ping_pong_stays_inside(v in finite(), min in finite(), gap in 0.5f32..50.0) {
        let max = min + gap;
        let got = ping_pong(v, min, max);
        prop_assert!(got >= min - 1e-3 && got <= max + 1e-3);
    }

    #[test]
    fn snap_lands_on_a_multiple(v in finite(), step in 0.5f32..20.0) {
        let got = snap(v, step);
        let ratio = got / step;
        prop_assert!((ratio - ratio.round()).abs() < 1e-3);
        prop_assert!((got - v).abs() <= step * 0.5 + 1e-3);
    }

    #[test]
    fn snap_to_list_picks_the_nearest(v in finite(), list in prop::collection::vec(finite(), 1..12)) {
        let got = snap_to_list(v, &list);
        prop_assert!(list.contains(&got));
        prop_assert!(list.iter().all(|c| (v - got).abs() <= (v - c).abs()));
    }

    #[test]
    fn a_seeded_range_stays_inside(seed in any::<u64>(), a in finite(), gap in 0.5f32..50.0) {
        let mut random = SeededRandom::new(seed);
        for _ in 0..32 {
            let v = random.range(a, a + gap);
            prop_assert!(v >= a && v <= a + gap);
        }
    }

    #[test]
    fn interpolating_numbers_hits_the_ends(a in finite(), b in finite()) {
        prop_assert_eq!(a.interpolate(&b, 0.0), a);
        prop_assert_eq!(a.interpolate(&b, 1.0), b);
    }

    #[test]
    fn interpolating_colors_keeps_alpha_and_ends(a in any::<u32>(), b in any::<u32>()) {
        let (a, b) = (Argb(a), Argb(b));
        prop_assert_eq!(a.interpolate(&b, 0.0), a);
        prop_assert_eq!(a.interpolate(&b, 1.0), b);
        let mid = Interpolate::interpolate(&a, &b, 0.5);
        prop_assert!(mid.a().abs_diff(((u16::from(a.a()) + u16::from(b.a())) / 2) as u8) <= 1);
    }
}

#[test]
fn degenerate_inputs_are_defined() {
    assert_eq!(inverse_lerp(2.0, 2.0, 5.0), 0.0);
    assert_eq!(remap(5.0, 2.0, 2.0, 10.0, 20.0), 10.0);
    assert_eq!(wrap(5.0, 3.0, 3.0), 3.0);
    assert_eq!(ping_pong(5.0, 3.0, 3.0), 3.0);
    assert_eq!(snap(5.2, 0.0), 5.2);
    assert_eq!(snap_to_list(5.2, &[]), 5.2);
    assert_eq!(clamp(f32::NAN, 1.0, 2.0), 1.0);
    assert_eq!(clamp(5.0, 2.0, 1.0), 2.0);
}

#[test]
fn snap_within_only_captures_inside_the_radius() {
    assert_eq!(snap_within(10.4, &[0.0, 10.0, 20.0], 1.0), 10.0);
    assert_eq!(snap_within(13.0, &[0.0, 10.0, 20.0], 1.0), 13.0);
}

#[test]
fn ping_pong_folds_back() {
    assert_eq!(ping_pong(0.5, 0.0, 1.0), 0.5);
    assert_eq!(ping_pong(1.25, 0.0, 1.0), 0.75);
    assert_eq!(ping_pong(2.25, 0.0, 1.0), 0.25);
    assert_eq!(ping_pong(-0.25, 0.0, 1.0), 0.25);
}

#[test]
fn distribute_spreads_over_the_range_with_a_curve() {
    assert_eq!(
        distribute(0.0, 10.0, 5, &Ease::linear()),
        vec![0.0, 2.5, 5.0, 7.5, 10.0]
    );
    assert_eq!(distribute(3.0, 10.0, 1, &Ease::linear()), vec![3.0]);
    assert!(distribute(0.0, 1.0, 0, &Ease::linear()).is_empty());
    let eased = distribute(0.0, 16.0, 3, &Ease::quad_in());
    assert_eq!(eased, vec![0.0, 4.0, 16.0]);
}

#[test]
fn seeded_random_is_reproducible_and_shuffles_a_permutation() {
    let mut a = SeededRandom::new(42);
    let mut b = SeededRandom::new(42);
    let mut c = SeededRandom::new(43);
    let first: Vec<f32> = (0..16).map(|_| a.unit()).collect();
    let second: Vec<f32> = (0..16).map(|_| b.unit()).collect();
    let other: Vec<f32> = (0..16).map(|_| c.unit()).collect();
    assert_eq!(first, second);
    assert_ne!(first, other);
    let mut items: Vec<u32> = (0..50).collect();
    SeededRandom::new(9).shuffle(&mut items);
    assert_ne!(items, (0..50).collect::<Vec<u32>>());
    items.sort_unstable();
    assert_eq!(items, (0..50).collect::<Vec<u32>>());
    assert!([1, 2, 3].contains(SeededRandom::new(1).pick(&[1, 2, 3]).unwrap()));
    assert!(SeededRandom::new(1).pick::<u32>(&[]).is_none());
}

#[test]
fn pipe_applies_left_to_right() {
    let double_then_add = pipe(|x: f32| x * 2.0, |x: f32| x + 1.0);
    assert_eq!(double_then_add(3.0), 7.0);
    let three = pipe(double_then_add, |x: f32| wrap(x, 0.0, 5.0));
    assert_eq!(three(3.0), 2.0);
}

#[test]
fn composite_values_interpolate_per_component() {
    assert_eq!([0.0f32, 10.0].interpolate(&[10.0, 20.0], 0.5), [5.0, 15.0]);
    assert_eq!((0.0f32, 2.0f64).interpolate(&(4.0, 4.0), 0.5), (2.0, 3.0));
    let shape = Interpolate::interpolate(&CornerRadius4::all(0.0), &CornerRadius4::all(16.0), 0.25);
    assert_eq!(shape, CornerRadius4::all(4.0));
}

#[test]
fn colors_go_the_short_way_around_the_hue_circle() {
    let a = Oklch {
        lightness: 0.6,
        chroma: 0.1,
        hue: 350.0,
    };
    let b = Oklch { hue: 10.0, ..a };
    let mid = Interpolate::interpolate(&a, &b, 0.5);
    assert!(mid.hue < 1.0 || mid.hue > 359.0, "{}", mid.hue);
}
