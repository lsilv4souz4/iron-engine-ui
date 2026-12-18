//! Shared by the feedback tests of every component crate (included with
//! `#[path]`, next to `interaction_contract.rs`): what every component that
//! asks for feedback keeps.

#![allow(dead_code)]

use iron_engine_core::core::conductor::VirtualClock;
use iron_engine_core::core::feedback::{take_feedback_requests, FeedbackKind};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::js::events::DomEventKind;

use super::interaction_contract::Bench;

/// Builds a component.
pub type MakeWidget = Box<dyn Fn() -> Box<dyn Widget>>;

/// One row of the table: a component, the kind one tap on its middle asks
/// for, and the same component disabled.
pub struct FeedbackCase {
    pub name: &'static str,
    pub kind: FeedbackKind,
    pub make: MakeWidget,
    pub make_disabled: MakeWidget,
}

/// The requests since the last call.
pub fn asked() -> Vec<FeedbackKind> {
    take_feedback_requests()
}

/// One activation asks for exactly one request of `kind`; building, laying
/// out, hovering, focusing and resting ask for nothing.
pub fn asks_once_per_activation(
    name: &str,
    make: &dyn Fn() -> Box<dyn Widget>,
    kind: FeedbackKind,
) {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let _ = asked();
    let mut bench = Bench::new(make());
    bench.settle();
    assert_eq!(asked(), [], "{name}: built and laid out");
    bench.hover();
    bench.kind(DomEventKind::Focus);
    bench.settle();
    assert_eq!(asked(), [], "{name}: hovered and focused");
    bench.tap();
    assert_eq!(asked(), [kind], "{name}: one tap, one request");
    bench.settle();
    bench.leave();
    bench.kind(DomEventKind::Blur);
    bench.settle();
    assert_eq!(asked(), [], "{name}: at rest again");
}

/// A disabled component asks for nothing, by pointer or by keyboard.
pub fn asks_nothing_while_disabled(name: &str, make: &dyn Fn() -> Box<dyn Widget>) {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let _ = asked();
    let mut bench = Bench::new(make());
    bench.settle();
    bench.hover();
    bench.kind(DomEventKind::Focus);
    bench.tap();
    for key in [
        vk::Enter,
        vk::Space,
        vk::ArrowRight,
        vk::ArrowLeft,
        vk::Home,
        vk::End,
    ] {
        bench.key(key, false);
    }
    bench.settle();
    assert_eq!(asked(), [], "{name}: disabled");
}

/// The contract of one row.
pub fn keeps_the_feedback_contract(case: &FeedbackCase) {
    asks_once_per_activation(case.name, &*case.make, case.kind);
    asks_nothing_while_disabled(case.name, &*case.make_disabled);
}

/// A key press on the focused component asks for `expected`.
pub fn a_key_asks(name: &str, widget: Box<dyn Widget>, keys: &[u32], expected: &[FeedbackKind]) {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let _ = asked();
    let mut bench = Bench::new(widget);
    bench.kind(DomEventKind::Focus);
    for key in keys {
        bench.key(*key, false);
    }
    bench.settle();
    assert_eq!(asked(), expected, "{name}");
}

/// A change made from code (a setter, a bound source) asks for nothing.
pub fn code_asks_nothing(name: &str, change: impl FnOnce()) {
    let _ = asked();
    change();
    assert_eq!(asked(), [], "{name}: a change from code");
}
