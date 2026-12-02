//! The pieces shared by dragging widgets: the slop gate, the velocity
//! estimate, the throw and the choice of a resting height.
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

use md3_design::motion::math::snap_point_within;
use md3_design::motion::{
    DecaySolver, DragAxis, DragGate, DragGateState, Inertia, InertiaBounds, InertiaSnap,
    VelocityTracker,
};

fn run(inertia: &mut Inertia) {
    let mut frames = 0;
    while inertia.step(1.0 / 60.0) {
        frames += 1;
        assert!(frames < 10_000, "it never stopped");
    }
}

#[test]
fn snap_within_a_radius_captures_only_near_points() {
    let points = [[0.0, 0.0], [100.0, 0.0], [0.0, 100.0]];
    assert_eq!(snap_point_within([90.0, 10.0], &points, 20.0), [100.0, 0.0]);
    assert_eq!(snap_point_within([50.0, 50.0], &points, 20.0), [50.0, 50.0]);
    assert_eq!(snap_point_within([50.0, 50.0], &[], 20.0), [50.0, 50.0]);
    // Each axis alone is within the radius, but the point is not.
    assert_eq!(snap_point_within([15.0, 15.0], &points, 20.0), [15.0, 15.0]);
}

#[test]
fn a_dominant_gate_rejects_the_cross_axis() {
    let gate = DragGate::dominant(DragAxis::X, 8.0);
    assert_eq!(gate.classify(4.0, 2.0), DragGateState::Pending);
    assert_eq!(gate.classify(9.0, 2.0), DragGateState::Dragging);
    assert_eq!(gate.classify(2.0, 9.0), DragGateState::Rejected);
    assert_eq!(gate.classify(-9.0, 2.0), DragGateState::Dragging);
}

#[test]
fn an_along_gate_looks_at_its_axis_only() {
    let gate = DragGate::along(DragAxis::Y, 4.0);
    assert_eq!(gate.classify(50.0, 3.0), DragGateState::Pending);
    assert_eq!(gate.classify(50.0, -5.0), DragGateState::Dragging);
    let free = DragGate::along(DragAxis::Free, 5.0);
    assert_eq!(free.classify(3.0, 3.0), DragGateState::Pending);
    assert_eq!(free.classify(4.0, 4.0), DragGateState::Dragging);
}

#[test]
fn velocity_is_measured_on_the_tick_clock() {
    let mut tracker = VelocityTracker::default();
    tracker.advance(0.01);
    tracker.sample(10.0);
    assert!((tracker.value() - 1000.0).abs() < 0.5);
    tracker.advance(0.01);
    tracker.sample(20.0);
    // 60% of the new speed plus 40% of the old one.
    assert!((tracker.value() - 1600.0).abs() < 0.5);
    assert!((tracker.at_release() - 1600.0).abs() < 0.5);
    tracker.advance(0.2);
    assert_eq!(tracker.at_release(), 0.0, "stopped before lifting");
}

#[test]
fn a_throw_with_nothing_to_hit_rests_where_the_decay_says() {
    let mut inertia = Inertia::new([10.0, 0.0], [500.0, 0.0]);
    let free = DecaySolver::new(10.0, 500.0)
        .with_velocity_threshold(1.0)
        .target();
    assert!((inertia.landing()[0] - free).abs() < 1e-3);
    run(&mut inertia);
    assert!((inertia.position()[0] - free).abs() < 1e-3);
}

#[test]
fn a_throw_stops_inside_the_bounds() {
    let bounds = InertiaBounds::new([0.0, 0.0], [100.0, 50.0]);
    let mut inertia = Inertia::new([90.0, 40.0], [5000.0, -5000.0]).with_bounds(bounds);
    assert_eq!(inertia.landing(), [100.0, 0.0]);
    let mut frames = 0;
    while inertia.step(1.0 / 60.0) {
        let [x, y] = inertia.position();
        assert!((-0.01..=100.01).contains(&x), "x left the bounds: {x}");
        assert!((-0.01..=50.01).contains(&y), "y left the bounds: {y}");
        frames += 1;
        assert!(frames < 10_000);
    }
    assert_eq!(inertia.position(), [100.0, 0.0]);
}

#[test]
fn a_throw_lands_exactly_on_the_snap() {
    for hz in [30.0f32, 60.0, 144.0] {
        let mut inertia =
            Inertia::new([0.0, 0.0], [700.0, 0.0]).with_snap(InertiaSnap::Grid([100.0, 100.0]));
        let landing = inertia.landing();
        assert_eq!(landing[0] % 100.0, 0.0);
        while inertia.step(1.0 / hz) {}
        assert_eq!(inertia.position(), landing);
    }
}

#[test]
fn a_snap_behind_the_throw_still_goes_there() {
    let mut inertia =
        Inertia::new([140.0, 0.0], [20.0, 0.0]).with_snap(InertiaSnap::Grid([100.0, 100.0]));
    assert_eq!(inertia.landing()[0], 100.0);
    run(&mut inertia);
    assert_eq!(inertia.position()[0], 100.0);
}

#[test]
fn points_outside_the_bounds_are_not_candidates() {
    let inertia = Inertia::new([0.0, 0.0], [5000.0, 0.0])
        .with_bounds(InertiaBounds::new([0.0, 0.0], [300.0, 0.0]))
        .with_snap(InertiaSnap::Points {
            points: vec![[0.0, 0.0], [200.0, 0.0], [900.0, 0.0]],
            radius: None,
        });
    assert_eq!(inertia.landing(), [200.0, 0.0]);
}

#[test]
fn a_radius_lets_a_far_throw_rest_freely() {
    let free = Inertia::new([0.0, 0.0], [420.0, 0.0]).landing();
    let inertia = Inertia::new([0.0, 0.0], [420.0, 0.0]).with_snap(InertiaSnap::Points {
        points: vec![[500.0, 0.0]],
        radius: Some(20.0),
    });
    assert_eq!(inertia.landing(), free);
}

#[test]
fn nothing_to_do_does_no_work() {
    let mut inertia = Inertia::new([5.0, 5.0], [0.0, 0.0]);
    assert!(!inertia.step(1.0 / 60.0));
    let mut bad = Inertia::new([f32::NAN, 0.0], [f32::INFINITY, 0.0]);
    assert!(!bad.step(1.0 / 60.0));
    assert_eq!(bad.position(), [0.0, 0.0]);
}

#[test]
fn the_rest_of_a_fling_matches_the_decay_solver() {
    let rest = Inertia::rest(3.0, 6.0);
    let expected = 3.0 + f64::from(DecaySolver::new(0.0, 6.0).target());
    assert_eq!(rest, expected);
}

#[test]
fn detents_go_on_with_a_fling_and_to_the_nearest_without() {
    let heights = [0.0, 300.0, 600.0];
    assert_eq!(Inertia::pick_detent(&heights, 320.0, 0.0, 125.0), Some(1));
    assert_eq!(Inertia::pick_detent(&heights, 320.0, 500.0, 125.0), Some(2));
    assert_eq!(
        Inertia::pick_detent(&heights, 320.0, -500.0, 125.0),
        Some(1)
    );
    assert_eq!(
        Inertia::pick_detent(&heights, 280.0, -500.0, 125.0),
        Some(0)
    );
    assert_eq!(Inertia::pick_detent(&heights, 600.0, 500.0, 125.0), Some(2));
    assert_eq!(Inertia::pick_detent(&[], 0.0, 0.0, 125.0), None);
    // Equal heights: the later (taller) one wins the tie.
    assert_eq!(
        Inertia::pick_detent(&[0.0, 300.0, 300.0], 300.0, 0.0, 125.0),
        Some(2)
    );
}
