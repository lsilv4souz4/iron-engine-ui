//! `Timeline` driven by an explicit clock.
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
    global_time_scale, set_global_time_scale, At, Ease, ReducedMotion, Repeat, Timeline,
    TimelineDefaults, Tween,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn close(got: f32, want: f32) {
    assert!((got - want).abs() < 1e-3, "got {got}, want {want}");
}

/// A linear tween from 0 to 1 whose latest value lands in the returned cell.
fn probe(seconds: f32) -> (Tween<f32>, Rc<Cell<f32>>) {
    let cell = Rc::new(Cell::new(0.0));
    let out = cell.clone();
    let tween = Tween::from_to(0.0f32, 1.0)
        .with_duration(seconds)
        .with_ease(Ease::linear())
        .with_target(move |v| out.set(*v));
    (tween, cell)
}

type Log = Rc<RefCell<Vec<String>>>;

fn named(seconds: f32, name: &str, log: &Log) -> Tween<f32> {
    let (a, b, c, d) = (log.clone(), log.clone(), log.clone(), log.clone());
    let (n1, n2, n3, n4) = (
        name.to_owned(),
        name.to_owned(),
        name.to_owned(),
        name.to_owned(),
    );
    Tween::from_to(0.0f32, 1.0)
        .with_duration(seconds)
        .with_ease(Ease::linear())
        .with_on_start(move || a.borrow_mut().push(format!("{n1}:start")))
        .with_on_complete(move || b.borrow_mut().push(format!("{n2}:complete")))
        .with_on_reverse_complete(move || c.borrow_mut().push(format!("{n3}:back")))
        .with_on_repeat(move || d.borrow_mut().push(format!("{n4}:repeat")))
}

/// Children: a 0..1, b 0.5..1.5 (`-=0.5`), c 0.5..1 (`<`), d 1.25..2.25
/// (`>` + 0.25), label `mid` at 1, e 3..3.5 (label + 2).
#[test]
fn every_position_form_lands_where_the_model_says() {
    let (a, ca) = probe(1.0);
    let (b, cb) = probe(1.0);
    let (c, cc) = probe(0.5);
    let (d, cd) = probe(1.0);
    let (e, ce) = probe(0.5);
    let mut tl = Timeline::new()
        .with(a, At::End)
        .with(b, At::End.offset(-0.5))
        .with(c, At::WithPrevious)
        .with(d, At::AfterPrevious.offset(0.25));
    tl.label("mid", 1.0);
    tl.add(e, At::label("mid").offset(2.0));
    close(tl.duration(), 3.5);

    tl.seek(0.75);
    close(ca.get(), 0.75);
    close(cb.get(), 0.25);
    close(cc.get(), 0.5);
    tl.seek(2.0);
    close(ca.get(), 1.0);
    close(cb.get(), 1.0);
    close(cc.get(), 1.0);
    close(cd.get(), 0.75);
    tl.seek(3.25);
    close(ce.get(), 0.5);
}

#[test]
fn absolute_and_start_positions_and_unknown_labels() {
    let (a, _) = probe(1.0);
    let (b, cb) = probe(1.0);
    let (c, _) = probe(1.0);
    let mut tl = Timeline::new();
    tl.add(a, At::Time(2.0));
    tl.add(b, At::Start);
    tl.seek(0.5);
    close(cb.get(), 0.5);
    // A label that does not exist yet is created at the current end.
    tl.add(c, At::label("later"));
    assert_eq!(tl.label_time("later"), Some(3.0));
    close(tl.duration(), 4.0);
    // A negative result stops at the start.
    let (d, _) = probe(1.0);
    tl.add(d, At::Time(1.0).offset(-5.0));
    assert_eq!(tl.duration(), 4.0);
}

#[test]
fn a_float_converts_to_a_position_and_delay_shifts_a_child() {
    let (a, ca) = probe(1.0);
    let mut tl = Timeline::new();
    tl.add(a.with_delay(0.5), 1.0);
    close(tl.duration(), 2.5);
    tl.seek(1.25);
    close(ca.get(), 0.0);
    tl.seek(2.0);
    close(ca.get(), 0.5);
}

#[test]
fn playing_fires_callbacks_in_time_order() {
    let log: Log = Rc::default();
    let mut tl = Timeline::new()
        .with(named(1.0, "a", &log), At::End)
        .with(named(1.0, "b", &log), At::End);
    let (l1, l2) = (log.clone(), log.clone());
    tl.add_callback(move || l1.borrow_mut().push("cb".into()), 1.5);
    let mut tl = tl.with_on_complete(move || l2.borrow_mut().push("tl".into()));
    while tl.tick(0.25) {}
    assert_eq!(
        *log.borrow(),
        vec!["a:start", "a:complete", "b:start", "cb", "b:complete", "tl"]
    );
    assert!(!tl.tick(0.25), "zero frames after the end");
}

#[test]
fn seeking_never_fires_the_callbacks_it_skips() {
    let log: Log = Rc::default();
    let mut tl = Timeline::new()
        .with(named(1.0, "a", &log), At::End)
        .with(named(1.0, "b", &log), At::End);
    let l1 = log.clone();
    tl.add_callback(move || l1.borrow_mut().push("cb".into()), 0.5);
    tl.seek(1.5);
    tl.seek(0.25);
    tl.seek(2.0);
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());
    // A jump with events only fires what the landing crosses.
    tl.seek(0.25);
    tl.tick(0.5);
    assert_eq!(*log.borrow(), vec!["cb"]);
}

#[test]
fn reverse_runs_children_backwards_in_order() {
    let log: Log = Rc::default();
    let tl = Timeline::new()
        .with(named(1.0, "a", &log), At::End)
        .with(named(1.0, "b", &log), At::End);
    let l1 = log.clone();
    let mut tl = tl.with_on_reverse_complete(move || l1.borrow_mut().push("tl:back".into()));
    tl.seek(2.0);
    tl.reverse();
    assert!(tl.is_reversed());
    while tl.tick(0.25) {}
    assert_eq!(*log.borrow(), vec!["b:back", "a:back", "tl:back"]);
    close(tl.time(), 0.0);
}

#[test]
fn nesting_places_a_timeline_like_any_child() {
    let (a, ca) = probe(1.0);
    let (b, cb) = probe(1.0);
    let inner = Timeline::new().with(a, At::End).with(b, At::End);
    let (c, cc) = probe(1.0);
    let mut outer = Timeline::new().with(c, At::End).with(inner, At::End);
    close(outer.duration(), 3.0);
    outer.seek(1.5);
    close(cc.get(), 1.0);
    close(ca.get(), 0.5);
    close(cb.get(), 0.0);
    outer.seek(2.5);
    close(ca.get(), 1.0);
    close(cb.get(), 0.5);
}

#[test]
fn nested_time_scale_and_repeat_count_in_the_parent() {
    let (a, ca) = probe(1.0);
    let inner = Timeline::new()
        .with(a, At::End)
        .with_repeat(1)
        .with_time_scale(2.0);
    let mut outer = Timeline::new().with(inner, At::End);
    close(outer.duration(), 1.0);
    outer.seek(0.75);
    close(ca.get(), 0.5);
}

#[test]
fn playback_controls() {
    let (a, ca) = probe(2.0);
    let mut tl = Timeline::new().with(a, At::End);
    tl.tick(0.5);
    close(ca.get(), 0.25);
    tl.pause();
    assert!(tl.is_paused());
    assert!(!tl.tick(0.5));
    close(ca.get(), 0.25);
    tl.play();
    tl.set_time_scale(2.0);
    tl.tick(0.25);
    close(ca.get(), 0.5);
    tl.set_progress(0.75);
    close(tl.progress(), 0.75);
    close(ca.get(), 0.75);
    tl.restart();
    close(tl.time(), 0.0);
    close(ca.get(), 0.0);
}

#[test]
fn the_timeline_itself_repeats_and_yoyos() {
    let log: Log = Rc::default();
    let (a, ca) = probe(1.0);
    let l1 = log.clone();
    let mut tl = Timeline::new()
        .with(a, At::End)
        .with_repeat(1)
        .with_yoyo(true)
        .with_on_repeat(move || l1.borrow_mut().push("repeat".into()));
    close(tl.total_duration(), 2.0);
    tl.tick(0.75);
    close(ca.get(), 0.75);
    tl.tick(0.5); // t = 1.25: mirrored, local 0.75
    close(ca.get(), 0.75);
    assert_eq!(log.borrow().len(), 1);
    assert!(!tl.tick(5.0));
    close(ca.get(), 0.0);
}

#[test]
fn a_repeating_timeline_completes_children_and_restarts_them() {
    let log: Log = Rc::default();
    let mut tl = Timeline::new()
        .with(named(1.0, "a", &log), At::End)
        .with_repeat(1);
    while tl.tick(0.25) {}
    assert_eq!(
        *log.borrow(),
        vec!["a:start", "a:complete", "a:start", "a:complete"]
    );
}

#[test]
fn labels_report_current_next_and_previous() {
    let (a, _) = probe(4.0);
    let mut tl = Timeline::new().with(a, At::End);
    tl.label("one", 1.0);
    tl.label("two", 2.0);
    tl.label("three", 3.0);
    assert_eq!(tl.current_label(), None);
    assert_eq!(tl.next_label(), Some("one"));
    tl.seek("two");
    close(tl.time(), 2.0);
    assert_eq!(tl.current_label(), Some("two"));
    assert_eq!(tl.next_label(), Some("three"));
    assert_eq!(tl.previous_label(), Some("one"));
    tl.seek(2.5);
    assert_eq!(tl.current_label(), Some("two"));
    assert_eq!(tl.previous_label(), Some("two"));
    tl.seek("nope");
    close(tl.time(), 2.5);
}

#[test]
fn add_pause_stops_the_clock_and_play_goes_on() {
    let log: Log = Rc::default();
    let (a, ca) = probe(2.0);
    let mut tl = Timeline::new().with(a, At::End);
    let l1 = log.clone();
    tl.add_pause(
        1.0,
        Some(Box::new(move || l1.borrow_mut().push("p".into()))),
    );
    assert!(tl.tick(0.75));
    assert!(!tl.tick(0.75), "the pause ends the frames");
    close(tl.time(), 1.0);
    close(ca.get(), 0.5);
    assert!(tl.is_paused());
    assert_eq!(*log.borrow(), vec!["p"]);
    tl.play();
    assert!(tl.tick(0.5));
    close(tl.time(), 1.5);
    assert_eq!(log.borrow().len(), 1);
    // A seek jumps over a pause without stopping on it.
    tl.seek(0.5);
    tl.seek(1.5);
    assert!(!tl.is_paused());
}

#[test]
fn tween_to_scrubs_the_playhead_and_stops() {
    let (a, ca) = probe(4.0);
    let mut tl = Timeline::new().with(a, At::End);
    tl.label("end", 4.0);
    tl.tween_to("end", 1.0, Ease::linear());
    assert!(tl.tick(0.5));
    close(tl.time(), 2.0);
    close(ca.get(), 0.5);
    assert!(!tl.tick(0.5));
    close(tl.time(), 4.0);
    assert!(tl.is_paused());
    assert!(!tl.tick(0.5));
}

#[test]
fn defaults_fill_only_what_a_child_left_open() {
    let (a, ca) = (Tween::from_to(0.0f32, 1.0), Rc::new(Cell::new(0.0f32)));
    let out = ca.clone();
    let a = a.with_target(move |v| out.set(*v));
    let b = Tween::from_to(0.0f32, 1.0).with_duration(4.0);
    let mut tl = Timeline::new().with_defaults(
        TimelineDefaults::default()
            .with_duration(2.0)
            .with_ease(Ease::linear()),
    );
    tl.add(a, At::End);
    close(tl.duration(), 2.0);
    tl.add(b, At::End);
    close(tl.duration(), 6.0);
    tl.seek(1.0);
    close(ca.get(), 0.5);
}

#[test]
fn a_nested_timeline_keeps_the_placement_it_was_built_with() {
    let inner = Timeline::new()
        .with_defaults(TimelineDefaults::default().with_duration(1.0))
        .with(Tween::from_to(0.0f32, 1.0), At::End)
        .with(Tween::from_to(0.0f32, 1.0), At::End);
    let outer = Timeline::new()
        .with_defaults(TimelineDefaults::default().with_duration(5.0))
        .with(inner, At::End);
    close(outer.duration(), 2.0);
}

#[test]
fn global_speed_scales_root_clocks_only_once() {
    set_global_time_scale(2.0);
    assert_eq!(global_time_scale(), 2.0);
    let (a, ca) = probe(1.0);
    let inner = Timeline::new().with(a, At::End);
    let mut tl = Timeline::new().with(inner, At::End);
    tl.tick(0.25);
    close(ca.get(), 0.5);
    let mut tween = Tween::to(0.0f32, 1.0)
        .with_duration(1.0)
        .with_ease(Ease::linear());
    tween.tick(0.25);
    close(*tween.value(), 0.5);
    set_global_time_scale(0.0);
    assert!(!tween.tick(0.25));
    close(*tween.value(), 0.5);
    assert!(tween.is_active(), "a stopped world resumes where it was");
    set_global_time_scale(-3.0);
    assert_eq!(global_time_scale(), 0.0, "invalid values are ignored");
    set_global_time_scale(1.0);
}

#[test]
fn kill_and_revert_reach_every_child() {
    let (a, _) = probe(1.0);
    let value = Rc::new(Cell::new(0.0f32));
    let out = value.clone();
    let b = Tween::to(5.0f32, 9.0)
        .with_duration(1.0)
        .with_target(move |v| out.set(*v));
    let mut tl = Timeline::new().with(a, At::End).with(b, At::End);
    tl.seek(1.5);
    tl.kill();
    assert!(!tl.tick(0.1));
    let before = value.get();
    tl.seek(2.0);
    assert_eq!(value.get(), before);
    let reverted = Rc::new(Cell::new(0.0f32));
    let seen = reverted.clone();
    let c = Tween::to(5.0f32, 9.0)
        .with_duration(1.0)
        .with_target(move |v| seen.set(*v));
    let mut other = Timeline::new().with(c, At::End);
    other.seek(0.5);
    other.revert();
    assert_eq!(reverted.get(), 5.0);
}

#[test]
fn reduced_motion_compresses_the_whole_timeline() {
    let (a, ca) = probe(1.0);
    let (b, cb) = probe(1.0);
    let mut tl = Timeline::new()
        .with(a, At::End)
        .with(b, At::End)
        .with_repeat(Repeat::Forever)
        .with_reduced_motion(true);
    assert_eq!(ReducedMotion::default(), ReducedMotion::ShortFade);
    tl.tick(0.075);
    close(ca.get(), 1.0);
    close(cb.get(), 0.0);
    assert!(!tl.tick(0.075));
    close(cb.get(), 1.0);

    let (c, cc) = probe(1.0);
    let mut jump = Timeline::new()
        .with(c, At::End)
        .with_reduced_motion_policy(ReducedMotion::JumpToEnd)
        .with_reduced_motion(true);
    assert!(!jump.tick(0.001));
    close(cc.get(), 1.0);
}

#[test]
fn an_instant_only_timeline_finishes_on_its_first_tick() {
    let hits = Rc::new(Cell::new(0));
    let seen = hits.clone();
    let mut tl = Timeline::new();
    tl.add_callback(move || seen.set(seen.get() + 1), 0.0);
    assert!(!tl.tick(0.016));
    assert_eq!(hits.get(), 1);
    assert!(!tl.tick(0.016));
    assert_eq!(hits.get(), 1);
}

#[test]
fn a_callback_crossed_backwards_fires_again() {
    let hits = Rc::new(Cell::new(0));
    let seen = hits.clone();
    let (a, _) = probe(1.0);
    let mut tl = Timeline::new().with(a, At::End);
    tl.add_callback(move || seen.set(seen.get() + 1), 0.5);
    tl.tick(0.75);
    assert_eq!(hits.get(), 1);
    tl.reverse();
    while tl.tick(0.25) {}
    assert_eq!(hits.get(), 2);
}
