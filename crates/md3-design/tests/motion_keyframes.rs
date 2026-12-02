//! Keyframes and stagger, including the order and times of a 5x5 grid.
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

use md3_design::motion::{
    At, Ease, Keyframe, Keyframes, PropertyKeyframes, Stagger, StaggerAxis, StaggerFrom, Timeline,
    Tween,
};
use std::cell::Cell;
use std::rc::Rc;

fn close(got: f32, want: f32) {
    assert!((got - want).abs() < 1e-3, "got {got}, want {want}");
}

#[test]
fn a_list_goes_from_value_to_value_with_its_own_timing() {
    let keyframes = Keyframes::list(
        0.0f32,
        [
            Keyframe::new(10.0).with_duration(1.0),
            Keyframe::new(20.0).with_duration(1.0).with_delay(1.0),
            Keyframe::new(0.0)
                .with_duration(2.0)
                .with_ease(Ease::quad_in()),
        ],
    );
    close(keyframes.natural_duration().unwrap(), 5.0);
    close(keyframes.sample(0.1), 5.0); // 0.5 s
    close(keyframes.sample(0.3), 10.0); // 1.5 s: holding through the delay
    close(keyframes.sample(0.5), 15.0); // 2.5 s
    close(keyframes.sample(0.8), 15.0); // 4 s: halfway of quad_in is 0.25
    close(keyframes.sample(1.0), 0.0);
}

#[test]
fn percents_place_values_in_normalized_time() {
    let keyframes = Keyframes::percent([(100.0, 8.0f32), (0.0, 0.0), (25.0, 4.0)]);
    assert_eq!(keyframes.natural_duration(), None);
    close(keyframes.sample(0.125), 2.0);
    close(keyframes.sample(0.25), 4.0);
    close(keyframes.sample(0.625), 6.0);
}

#[test]
fn a_percent_list_holds_its_first_and_last_values_outside() {
    let keyframes = Keyframes::percent([(25.0, 4.0f32), (75.0, 8.0)]);
    close(keyframes.sample(0.0), 4.0);
    close(keyframes.sample(1.0), 8.0);
    close(keyframes.sample(0.5), 6.0);
}

#[test]
fn even_keyframes_and_a_curve_for_each_segment() {
    let linear = Keyframes::even([0.0f32, 10.0, 0.0]);
    close(linear.sample(0.25), 5.0);
    close(linear.sample(0.75), 5.0);
    let eased = Keyframes::even([0.0f32, 10.0]).with_ease_each(Ease::quad_in());
    close(eased.sample(0.5), 2.5);
}

#[test]
fn a_jump_between_two_stops_at_one_time_takes_the_later_value() {
    let keyframes = Keyframes::percent([(0.0, 0.0f32), (50.0, 1.0), (50.0, 5.0), (100.0, 5.0)]);
    close(keyframes.sample(0.25), 0.5);
    close(keyframes.sample(0.5), 5.0);
}

#[test]
fn a_tween_plays_keyframes_for_their_natural_length() {
    let keyframes = Keyframes::list(
        0.0f32,
        [
            Keyframe::new(1.0).with_duration(1.0),
            Keyframe::new(3.0).with_duration(1.0),
        ],
    );
    let mut tween = Tween::keyframes(keyframes);
    assert_eq!(tween.total_duration(), 2.0);
    tween.tick(0.5);
    close(*tween.value(), 0.5);
    assert!(!tween.tick(1.5));
    assert_eq!(*tween.value(), 3.0);
}

#[test]
fn a_tween_stretches_percent_keyframes_and_takes_an_overall_curve() {
    let keyframes = Keyframes::percent([(0.0, 0.0f32), (100.0, 10.0)]);
    let mut tween = Tween::keyframes(keyframes)
        .with_duration(2.0)
        .with_ease(Ease::quad_in());
    tween.tick(1.0);
    close(*tween.value(), 2.5);
}

#[test]
fn properties_each_follow_their_own_track() {
    let props = PropertyKeyframes::new()
        .with_track("x", Keyframes::even([0.0f32, 100.0, 0.0]))
        .with_track("y", Keyframes::percent([(0.0, 0.0f32), (100.0, 10.0)]));
    let frame = props.sample(0.25);
    close(frame.get("x").unwrap(), 50.0);
    close(frame.get("y").unwrap(), 2.5);
    assert!(frame.get("z").is_none());
    assert_eq!(frame.iter().count(), 2);

    let mut tween = props.into_tween().with_duration(1.0);
    tween.tick(0.75);
    close(tween.value().get("x").unwrap(), 50.0);
    close(tween.value().get("y").unwrap(), 7.5);
}

#[test]
fn each_and_amount_on_a_line() {
    let delays = Stagger::each(0.1).delays(5);
    for (got, want) in delays.iter().zip([0.0, 0.1, 0.2, 0.3, 0.4]) {
        close(*got, want);
    }
    let spread = Stagger::amount(1.0).delays(5);
    for (got, want) in spread.iter().zip([0.0, 0.25, 0.5, 0.75, 1.0]) {
        close(*got, want);
    }
    assert!(Stagger::each(0.1).delays(0).is_empty());
    assert_eq!(Stagger::each(0.1).delays(1), vec![0.0]);
}

#[test]
fn from_every_origin_on_a_line() {
    let delays = |from| Stagger::amount(1.0).with_from(from).delays(5);
    let check = |got: Vec<f32>, want: [f32; 5]| {
        for (g, w) in got.iter().zip(want) {
            close(*g, w);
        }
    };
    check(delays(StaggerFrom::End), [1.0, 0.75, 0.5, 0.25, 0.0]);
    check(delays(StaggerFrom::Center), [1.0, 0.5, 0.0, 0.5, 1.0]);
    check(delays(StaggerFrom::Edges), [0.0, 0.5, 1.0, 0.5, 0.0]);
    check(
        delays(StaggerFrom::Index(1)),
        [1.0 / 3.0, 0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0],
    );
}

#[test]
fn random_is_a_reproducible_permutation() {
    let a = Stagger::amount(1.0)
        .with_from(StaggerFrom::Random(4))
        .delays(8);
    let b = Stagger::amount(1.0)
        .with_from(StaggerFrom::Random(4))
        .delays(8);
    assert_eq!(a, b);
    let other = Stagger::amount(1.0)
        .with_from(StaggerFrom::Random(5))
        .delays(8);
    assert_ne!(a, other);
    let mut sorted = a.clone();
    sorted.sort_by(f32::total_cmp);
    let line = Stagger::amount(1.0).delays(8);
    for (x, y) in sorted.iter().zip(&line) {
        close(*x, *y);
    }
    assert_ne!(a, line);
}

#[test]
fn a_curve_reshapes_the_distribution() {
    let delays = Stagger::amount(1.0).with_ease(Ease::quad_in()).delays(3);
    close(delays[1], 0.25);
    let edges = Stagger::amount(1.0)
        .with_from(StaggerFrom::Edges)
        .with_ease(Ease::quad_in())
        .delays(3);
    close(edges[0], 0.0);
    close(edges[1], 1.0);
}

/// 25 items, 5 per row, from the center: delay is the distance to the center
/// divided by the corner distance, times 5 steps of `each`.
#[test]
fn a_five_by_five_grid_from_the_center() {
    let delays = Stagger::each(0.1)
        .with_from(StaggerFrom::Center)
        .with_grid(5)
        .delays(25);
    assert_eq!(delays.len(), 25);
    let side = 0.5 / 8f32.sqrt();
    #[rustfmt::skip]
    let want = [
        8f32.sqrt(), 5f32.sqrt(), 2.0, 5f32.sqrt(), 8f32.sqrt(),
        5f32.sqrt(), 2f32.sqrt(), 1.0, 2f32.sqrt(), 5f32.sqrt(),
        2.0,         1.0,         0.0, 1.0,         2.0,
        5f32.sqrt(), 2f32.sqrt(), 1.0, 2f32.sqrt(), 5f32.sqrt(),
        8f32.sqrt(), 5f32.sqrt(), 2.0, 5f32.sqrt(), 8f32.sqrt(),
    ];
    for (i, (got, distance)) in delays.iter().zip(want).enumerate() {
        assert!(
            (got - distance * side).abs() < 1e-3,
            "item {i}: got {got}, want {}",
            distance * side
        );
    }
    // Order: the center first, the four corners last.
    let mut order: Vec<usize> = (0..25).collect();
    order.sort_by(|a, b| delays[*a].total_cmp(&delays[*b]));
    assert_eq!(order[0], 12);
    let mut last: Vec<usize> = order[21..].to_vec();
    last.sort_unstable();
    assert_eq!(last, vec![0, 4, 20, 24]);
    close(delays[0], 0.5);
}

#[test]
fn a_grid_axis_measures_along_one_direction_only() {
    let columns = Stagger::amount(1.0).with_grid(3).with_axis(StaggerAxis::X);
    let delays = columns.delays(9);
    for row in delays.chunks(3) {
        close(row[0], 0.0);
        close(row[1], 0.5);
        close(row[2], 1.0);
    }
    let rows = Stagger::amount(1.0)
        .with_grid(3)
        .with_axis(StaggerAxis::Y)
        .delays(9);
    close(rows[0], 0.0);
    close(rows[2], 0.0);
    close(rows[4], 0.5);
    close(rows[8], 1.0);
    // Steps along the axis count one `each` per column.
    let each = Stagger::each(0.1)
        .with_grid(4)
        .with_axis(StaggerAxis::X)
        .delays(8);
    close(each[3], 0.4);
}

#[test]
fn from_an_index_in_a_grid() {
    let delays = Stagger::amount(1.0)
        .with_from(StaggerFrom::Index(0))
        .with_grid(2)
        .delays(4);
    close(delays[0], 0.0);
    close(delays[3], 1.0);
    close(delays[1], 1.0 / 2f32.sqrt());
}

#[test]
fn a_timeline_staggers_its_children() {
    let cell = Rc::new(Cell::new(0.0f32));
    let out = cell.clone();
    let make = |i: usize| {
        let out = (i == 2).then(|| out.clone());
        Tween::from_to(0.0f32, 1.0)
            .with_duration(1.0)
            .with_ease(Ease::linear())
            .with_target(move |v| {
                if let Some(out) = &out {
                    out.set(*v);
                }
            })
    };
    let mut tl = Timeline::new();
    tl.add_staggered((0..3).map(make), &Stagger::each(0.5), At::Time(1.0));
    close(tl.duration(), 3.0);
    tl.seek(2.5);
    close(cell.get(), 0.5);
}
