//! The registry behind the inspector panel and the MCP tools.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

fn timeline(value: &MotionValue<f32>) -> Timeline {
    let other = MotionValue::new(0.0f32);
    let mut line = Timeline::new().with(
        value
            .from_to(0.0, 100.0)
            .with_duration(1.0)
            .with_ease(Ease::linear()),
        At::End,
    );
    line.label("meio", At::End);
    line.with(
        other
            .from_to(0.0, 1.0)
            .with_duration(1.0)
            .with_ease(Ease::linear()),
        At::End,
    )
}

fn find(name: &str, all: bool) -> Option<AnimationInfo> {
    list_animations(all).into_iter().find(|a| a.name == name)
}

#[test]
fn an_empty_scope_never_enters_the_registry() {
    let scope = MotionScope::new();
    let before = animation_source_count();
    scope.tick(1.0 / 60.0);
    assert_eq!(animation_source_count(), before);
}

#[test]
fn a_dropped_scope_is_forgotten_and_its_animations_are_freed() {
    let token = std::rc::Rc::new(());
    let held = token.clone();
    let scope = MotionScope::new();
    scope.add_named(
        "solta",
        Tween::from_to(0.0f32, 1.0)
            .with_duration(10.0)
            .with_on_update(move |_| {
                let _ = &held;
            }),
    );
    scope.tick(0.1);
    assert!(find("solta", false).is_some());
    assert_eq!(std::rc::Rc::strong_count(&token), 2);
    drop(scope);
    assert_eq!(
        std::rc::Rc::strong_count(&token),
        1,
        "only a weak reference"
    );
    assert!(find("solta", true).is_none());
    assert_eq!(animation_source_count(), 0);
}

#[test]
fn dead_scopes_do_not_pile_up() {
    for _ in 0..1_000 {
        let scope = MotionScope::new();
        scope.add(Tween::from_to(0.0f32, 1.0));
    }
    assert!(
        registered_source_slots() < 32,
        "{}",
        registered_source_slots()
    );
}

#[test]
fn lists_seeks_and_controls_a_timeline() {
    let value = MotionValue::new(0.0f32);
    let scope = MotionScope::new();
    scope.add_named("line", timeline(&value).with_paused(true));
    scope.tick(1.0 / 60.0);

    let info = find("line", false).expect("a paused timeline is listed");
    assert_eq!(info.state, AnimationState::Paused);
    assert_eq!(info.kind, "timeline");
    assert_eq!(info.duration, 2.0);
    assert!(info.seekable);
    assert_eq!(info.labels, vec![("meio".to_owned(), 1.0)]);

    assert!(seek_animation(info.id, 0.5));
    assert_eq!(value.get(), 50.0);
    assert!(seek_animation_label(info.id, "meio"));
    assert_eq!(value.get(), 100.0);
    assert!(!seek_animation_label(info.id, "nada"));
    assert_eq!(find("line", false).unwrap().time, 1.0);

    assert!(set_animation_speed(info.id, 2.0));
    assert!(set_animation_paused(info.id, false));
    assert_eq!(find("line", false).unwrap().state, AnimationState::Playing);
    scope.tick(0.25);
    let at = find("line", false).unwrap().time;
    assert!(
        (at - 1.5).abs() < 1e-3,
        "half a second at double speed: {at}"
    );
    assert!(!seek_animation(u64::MAX, 0.0));
}

#[test]
fn finished_animations_are_only_listed_on_request() {
    let scope = MotionScope::new();
    scope.add_named("curta", Tween::from_to(0.0f32, 1.0).with_duration(0.1));
    scope.tick(1.0);
    assert!(find("curta", false).is_none());
    assert_eq!(find("curta", true).unwrap().state, AnimationState::Finished);
}

#[test]
fn pausing_everything_stops_the_frames_and_resuming_asks_for_one() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    let value = MotionValue::new(0.0f32);
    let scope = MotionScope::new();
    let mut view = scope.view(FlexContainer::col());
    view.set_wakeup_notifier(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    scope.add_named("anda", value.from_to(0.0, 1.0).with_duration(1.0));
    assert!(view.tick(0.1));
    let wakes_before = wakes.load(Ordering::SeqCst);

    pause_all_animations();
    assert!(animations_paused());
    assert!(!view.tick(0.1), "no frames while everything is paused");
    assert!(!scope.is_busy());
    let held = value.get();
    assert_eq!(wakes.load(Ordering::SeqCst), wakes_before);

    resume_all_animations();
    assert!(!animations_paused());
    assert_eq!(global_time_scale(), 1.0);
    assert!(
        wakes.load(Ordering::SeqCst) > wakes_before,
        "asked for a frame"
    );
    assert!(scope.is_busy());
    assert!(view.tick(0.1));
    assert!(value.get() > held);
}

/// Resuming must reach a scope that rests inside a page. The pages keep
/// their children's idleness until something marks (the wrappers tick
/// through the scheduler), and the scope's busy flag changed with no mark:
/// the page stayed idle, and the timeline never ran again.
#[test]
fn resuming_reaches_a_scope_resting_inside_a_page() {
    use iron_engine_ui::core::widget::tick_child;
    let value = MotionValue::new(0.0f32);
    let scope = MotionScope::new();
    let mut page: Box<dyn Widget> =
        Box::new(FlexContainer::col().with_child(scope.view(FlexContainer::col())));
    scope.add_named("anda_na_pagina", value.from_to(0.0, 1.0).with_duration(1.0));
    assert!(tick_child(page.as_mut(), 0.1));
    pause_all_animations();
    for _ in 0..3 {
        let _ = tick_child(page.as_mut(), 0.1);
    }
    assert!(
        !tick_child(page.as_mut(), 0.1),
        "the page rests while paused"
    );
    let held = value.get();
    resume_all_animations();
    assert!(
        tick_child(page.as_mut(), 0.1),
        "the page ticks after resuming"
    );
    assert!(value.get() > held, "the animation moved");
}

#[test]
fn setting_the_global_speed_back_from_zero_also_wakes() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    let scope = MotionScope::new();
    let mut view = scope.view(FlexContainer::col());
    view.set_wakeup_notifier(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    scope.add(Tween::from_to(0.0f32, 1.0).with_duration(1.0));
    set_global_time_scale(0.0);
    assert!(!view.tick(0.1));
    let before = wakes.load(Ordering::SeqCst);
    set_global_time_scale(0.5);
    assert!(wakes.load(Ordering::SeqCst) > before);
    set_global_time_scale(1.0);
}

#[test]
fn a_resting_scope_does_no_work_for_the_registry() {
    let value = MotionValue::new(0.0f32);
    let scope = MotionScope::new();
    let mut view = scope.view(FlexContainer::col());
    scope.add_named("parada", timeline(&value).with_paused(true));
    assert!(!view.tick(1.0 / 60.0));
    assert!(!scope.is_busy());
}
