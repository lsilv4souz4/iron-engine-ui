//! `Tween` driven by an explicit clock.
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

use md3_design::motion::{AnimationEnd, Ease, ReducedMotion, Repeat, Tween};
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

fn close(got: f32, want: f32) {
    assert!((got - want).abs() < 1e-3, "got {got}, want {want}");
}

fn linear(from: f32, to: f32, seconds: f32) -> Tween<f32> {
    Tween::to(from, to)
        .with_duration(seconds)
        .with_ease(Ease::linear())
}

fn log() -> Rc<RefCell<Vec<&'static str>>> {
    Rc::new(RefCell::new(Vec::new()))
}

fn logged(tween: Tween<f32>, events: &Rc<RefCell<Vec<&'static str>>>) -> Tween<f32> {
    let (a, b, c, d) = (
        events.clone(),
        events.clone(),
        events.clone(),
        events.clone(),
    );
    let e = events.clone();
    tween
        .with_on_start(move || a.borrow_mut().push("start"))
        .with_on_update(move |_| b.borrow_mut().push("update"))
        .with_on_repeat(move || c.borrow_mut().push("repeat"))
        .with_on_complete(move || d.borrow_mut().push("complete"))
        .with_on_reverse_complete(move || e.borrow_mut().push("reverse"))
}

#[test]
fn eased_values_follow_the_curve() {
    let mut tween = Tween::to(0.0f32, 100.0)
        .with_duration(1.0)
        .with_ease(Ease::quad_out());
    for want in [43.75, 75.0, 93.75, 100.0] {
        tween.tick(0.25);
        close(*tween.value(), want);
    }
}

#[test]
fn delay_holds_the_start_value() {
    let mut tween = linear(0.0, 10.0, 1.0).with_delay(0.5);
    assert!(tween.tick(0.25));
    close(*tween.value(), 0.0);
    tween.tick(0.5); // 0.25 of delay left, 0.25 of play
    close(*tween.value(), 2.5);
}

#[test]
fn repeat_pause_and_yoyo_follow_the_timing_model() {
    let mut tween = linear(0.0, 100.0, 1.0)
        .with_repeat(2)
        .with_repeat_delay(0.5)
        .with_yoyo(true);
    assert_eq!(tween.total_duration(), 4.0);
    let mut at = |dt: f32, want: f32| {
        tween.tick(dt);
        close(*tween.value(), want);
    };
    at(0.5, 50.0);
    at(0.75, 100.0); // t = 1.25: inside the pause after the first iteration
    at(0.5, 75.0); // t = 1.75: 0.25 into the mirrored iteration
    at(0.75, 0.0); // t = 2.5: end of the mirrored iteration, 0 and paused
    at(0.75, 25.0); // t = 3.25: third iteration, forward again
    at(0.75, 100.0); // t = 4
    assert!(!tween.tick(0.1));
}

#[test]
fn repeat_without_yoyo_restarts() {
    let mut tween = linear(0.0, 10.0, 1.0).with_repeat(1);
    tween.tick(1.25);
    close(*tween.value(), 2.5);
    tween.tick(0.75);
    close(*tween.value(), 10.0);
    assert!(!tween.is_active());
}

#[test]
fn an_odd_yoyo_ends_on_the_start_value() {
    let mut tween = linear(3.0, 10.0, 1.0).with_repeat(1).with_yoyo(true);
    tween.tick(5.0);
    assert_eq!(*tween.value(), 3.0);
}

#[test]
fn repeating_forever_never_ends() {
    let mut tween = linear(0.0, 1.0, 0.5).with_repeat(Repeat::Forever);
    assert_eq!(tween.total_duration(), f32::INFINITY);
    for _ in 0..1000 {
        assert!(tween.tick(0.1));
    }
}

#[test]
fn zero_frames_after_the_end() {
    let updates = Rc::new(Cell::new(0));
    let seen = updates.clone();
    let mut tween = linear(0.0, 1.0, 0.1).with_on_update(move |_| seen.set(seen.get() + 1));
    assert!(tween.tick(0.05));
    assert!(!tween.tick(0.05));
    let after = updates.get();
    for _ in 0..10 {
        assert!(!tween.tick(1.0));
    }
    assert_eq!(updates.get(), after);
    assert_eq!(*tween.value(), 1.0);
}

#[test]
fn callbacks_fire_in_order_and_once() {
    let events = log();
    let mut tween = logged(linear(0.0, 1.0, 1.0).with_repeat(1), &events);
    tween.tick(0.5);
    tween.tick(1.0); // crosses into the second iteration
    tween.tick(1.0); // ends
    assert_eq!(
        *events.borrow(),
        vec!["start", "update", "update", "repeat", "update", "complete"]
    );
}

#[test]
fn reversing_plays_back_and_reports_it() {
    let events = log();
    let mut tween = logged(linear(0.0, 10.0, 1.0), &events);
    tween.tick(0.5);
    tween.reverse();
    assert!(tween.is_reversed());
    assert!(tween.tick(0.25));
    close(*tween.value(), 2.5);
    assert!(!tween.tick(0.5));
    assert_eq!(*tween.value(), 0.0);
    assert_eq!(events.borrow().last().copied(), Some("reverse"));
    assert!(!tween.tick(0.5));
}

#[test]
fn from_starts_on_the_given_value_and_reverts_to_the_current_one() {
    let mut tween = Tween::from(50.0f32, 10.0)
        .with_duration(1.0)
        .with_ease(Ease::linear());
    assert_eq!(*tween.value(), 50.0);
    tween.tick(0.5);
    close(*tween.value(), 30.0);
    tween.revert();
    assert_eq!(*tween.value(), 10.0);
    assert!(!tween.tick(0.1));
}

#[test]
fn from_to_and_set() {
    let mut a = Tween::from_to(1.0f32, 3.0)
        .with_duration(1.0)
        .with_ease(Ease::linear());
    assert_eq!(*a.value(), 1.0);
    a.tick(0.5);
    close(*a.value(), 2.0);

    let events = log();
    let mut set = logged(Tween::set(1.0f32, 9.0), &events);
    assert_eq!(*set.value(), 1.0);
    assert!(!set.tick(0.016));
    assert_eq!(*set.value(), 9.0);
    assert_eq!(*events.borrow(), vec!["start", "update", "complete"]);
    assert!(!set.tick(0.016));
    assert_eq!(events.borrow().len(), 3);
    set.revert();
    assert_eq!(*set.value(), 1.0);
}

#[test]
fn set_waits_for_its_delay() {
    let mut set = Tween::set(0.0f32, 1.0).with_delay(0.2);
    assert!(set.tick(0.1));
    assert_eq!(*set.value(), 0.0);
    assert!(!set.tick(0.1));
    assert_eq!(*set.value(), 1.0);
}

#[test]
fn kill_stops_without_callbacks() {
    let events = log();
    let mut tween = logged(linear(0.0, 10.0, 1.0), &events);
    tween.tick(0.5);
    let before = events.borrow().len();
    tween.kill();
    assert!(!tween.tick(0.5));
    close(*tween.value(), 5.0);
    tween.seek(1.0);
    close(*tween.value(), 5.0);
    assert_eq!(events.borrow().len(), before);
}

#[test]
fn seeking_renders_without_callbacks_and_does_not_restart_them() {
    let events = log();
    let mut tween = logged(linear(0.0, 10.0, 1.0), &events);
    tween.seek(0.75);
    close(*tween.value(), 7.5);
    assert!(events.borrow().is_empty());
    tween.tick(0.1);
    assert_eq!(*events.borrow(), vec!["update"]);
    tween.seek_with_events(0.0);
    assert_eq!(events.borrow().last().copied(), Some("reverse"));
}

#[test]
fn progress_time_scale_and_pause() {
    let mut tween = linear(0.0, 10.0, 2.0).with_repeat(1);
    tween.set_progress(0.5);
    close(tween.progress(), 0.5);
    close(tween.total_progress(), 0.25);
    close(*tween.value(), 5.0);
    tween.set_time_scale(2.0);
    tween.tick(0.25); // half a second of tween time
    close(*tween.value(), 7.5);
    tween.pause();
    assert!(!tween.tick(0.25));
    close(*tween.value(), 7.5);
    assert!(!tween.is_active());
    tween.play();
    assert!(tween.tick(0.2));
    close(*tween.value(), 9.5);
    tween.restart();
    assert_eq!(*tween.value(), 0.0);
    assert!(tween.is_active());
}

#[test]
fn repeat_refresh_recomputes_the_end_on_each_iteration() {
    let mut tween = linear(0.0, 10.0, 1.0)
        .with_repeat(2)
        .with_repeat_refresh(|current: &f32| current + 10.0);
    tween.tick(1.5);
    close(*tween.value(), 15.0);
    tween.tick(1.0);
    close(*tween.value(), 25.0);
    tween.tick(0.5);
    close(*tween.value(), 30.0);
}

#[test]
fn the_end_can_be_awaited() {
    let waker = Waker::noop();
    let mut context = Context::from_waker(waker);

    let mut tween = linear(0.0, 1.0, 1.0);
    let mut done = pin!(tween.then());
    assert_eq!(done.as_mut().poll(&mut context), Poll::Pending);
    tween.tick(2.0);
    assert_eq!(
        done.as_mut().poll(&mut context),
        Poll::Ready(AnimationEnd::Completed)
    );

    let mut killed = linear(0.0, 1.0, 1.0);
    let mut stopped = pin!(killed.then());
    killed.kill();
    assert_eq!(
        stopped.as_mut().poll(&mut context),
        Poll::Ready(AnimationEnd::Killed)
    );

    let mut dropped = linear(0.0, 1.0, 1.0);
    let mut gone = pin!(dropped.then());
    drop(dropped);
    assert_eq!(
        gone.as_mut().poll(&mut context),
        Poll::Ready(AnimationEnd::Killed)
    );

    let mut finished = linear(0.0, 1.0, 1.0);
    finished.tick(2.0);
    let mut late = pin!(finished.then());
    assert_eq!(
        late.as_mut().poll(&mut context),
        Poll::Ready(AnimationEnd::Completed)
    );
}

#[test]
fn bad_clock_values_do_nothing() {
    let mut tween = linear(0.0, 10.0, 1.0)
        .with_duration(f32::NAN)
        .with_delay(-1.0);
    assert_eq!(tween.total_duration(), 0.0);
    let mut other = linear(0.0, 10.0, 1.0);
    other.tick(f32::NAN);
    other.tick(-5.0);
    other.tick(f32::INFINITY);
    assert_eq!(*other.value(), 0.0);
    tween.tick(0.0);
    assert_eq!(*tween.value(), 10.0);
}

#[test]
fn reduced_motion_defaults_to_a_short_fade_without_repeats() {
    let mut tween = linear(0.0, 10.0, 3.0)
        .with_delay(1.0)
        .with_repeat(Repeat::Forever)
        .with_yoyo(true)
        .with_reduced_motion(true);
    assert_eq!(ReducedMotion::default(), ReducedMotion::ShortFade);
    assert!(tween.tick(0.075));
    close(*tween.value(), 5.0);
    assert!(!tween.tick(0.075));
    assert_eq!(*tween.value(), 10.0);
}

#[test]
fn reduced_motion_can_jump_to_the_end() {
    let events = log();
    let mut tween = logged(linear(0.0, 10.0, 3.0), &events)
        .with_reduced_motion_policy(ReducedMotion::JumpToEnd)
        .with_reduced_motion(true);
    assert!(!tween.tick(0.001));
    assert_eq!(*tween.value(), 10.0);
    assert_eq!(events.borrow().last().copied(), Some("complete"));
}

#[test]
fn a_short_tween_keeps_its_length_under_reduced_motion() {
    let mut tween = linear(0.0, 10.0, 0.1).with_reduced_motion(true);
    tween.tick(0.05);
    close(*tween.value(), 5.0);
}

#[test]
fn the_default_curve_is_material() {
    let mut tween = Tween::to(0.0f32, 1.0).with_duration(1.0);
    tween.tick(0.3);
    close(*tween.value(), Ease::emphasized().sample(0.3));
}
