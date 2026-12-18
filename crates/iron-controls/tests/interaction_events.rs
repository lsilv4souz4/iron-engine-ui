//! Interaction events on the controls: the same callbacks, signals, long
//! press, double click and repeat on every one, from one implementation.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use iron_controls::actions::{ButtonVariant, Md3Button, Md3Fab};
use iron_controls::icon_button::Md3IconButton;
use iron_controls::inputs::{Md3Select, Md3TextField};
use iron_controls::selection::{CheckState, Md3Checkbox, Md3Chip, Md3Switch};
use iron_controls::widget_kit::interaction_events::{
    HoldPoll, HoldTick, HoldTimer, HoldTiming, InteractionEvents, InteractionSignals,
    InteractionSnapshot,
};
use iron_engine_core::core::conductor::VirtualClock;
use iron_engine_core::core::graph::Owner;
use iron_engine_core::core::prop::Prop;
use iron_engine_core::js::events::{set_pointer_is_touch, DomEvent, DomEventKind};

mod support {
    pub mod interaction_contract;
}
use support::interaction_contract::{
    keeps_the_interaction_contract, keeps_the_repeat_contract, stays_idle_without_callbacks, Bench,
    Make, MakePlain, Probe,
};

const ICON: &str = "M0 0h24v24H0z";

/// Every control with the whole set of events, and whether a click on its
/// middle counts as an activation in the probe.
fn observed_controls() -> Vec<(&'static str, Make, bool)> {
    vec![
        (
            "button",
            Box::new(|p| {
                Box::new(observed!(
                    Md3Button::new("Save", ButtonVariant::Filled).with_on_click(p.activation()),
                    p
                ))
            }),
            true,
        ),
        (
            "fab",
            Box::new(|p| {
                Box::new(observed!(
                    Md3Fab::regular(ICON, "Add").with_on_click(p.activation()),
                    p
                ))
            }),
            true,
        ),
        (
            "icon button",
            Box::new(|p| {
                Box::new(observed!(
                    Md3IconButton::new(ICON, "Add").with_on_click(p.activation()),
                    p
                ))
            }),
            true,
        ),
        (
            "chip",
            Box::new(|p| {
                Box::new(observed!(
                    Md3Chip::assist("Filter").with_on_click(p.activation()),
                    p
                ))
            }),
            true,
        ),
        (
            "switch",
            Box::new(|p| Box::new(observed!(Md3Switch::new(false), p))),
            false,
        ),
        (
            "checkbox",
            Box::new(|p| Box::new(observed!(Md3Checkbox::new(CheckState::Unchecked), p))),
            false,
        ),
    ]
}

#[test]
fn every_control_keeps_the_interaction_contract() {
    for (name, make, activates) in observed_controls() {
        keeps_the_interaction_contract(name, &*make, activates);
    }
}

#[test]
fn a_control_without_callbacks_keeps_no_hold_and_asks_for_no_frame() {
    let plain: Vec<(&str, MakePlain)> = vec![
        (
            "button",
            Box::new(|| Box::new(Md3Button::new("Save", ButtonVariant::Filled))),
        ),
        ("fab", Box::new(|| Box::new(Md3Fab::regular(ICON, "Add")))),
        (
            "icon button",
            Box::new(|| Box::new(Md3IconButton::new(ICON, "Add"))),
        ),
        ("chip", Box::new(|| Box::new(Md3Chip::assist("Filter")))),
        ("switch", Box::new(|| Box::new(Md3Switch::new(false)))),
        (
            "checkbox",
            Box::new(|| Box::new(Md3Checkbox::new(CheckState::Unchecked))),
        ),
    ];
    for (name, make) in plain {
        stays_idle_without_callbacks(name, &*make);
    }
}

#[test]
fn the_events_cost_one_pointer_until_something_is_set() {
    assert_eq!(
        std::mem::size_of::<InteractionEvents>(),
        std::mem::size_of::<usize>()
    );
    let mut events = InteractionEvents::NONE;
    assert!(!events.is_set() && events.is_idle());
    events.set_repeat(false);
    assert!(!events.is_set(), "turning the repeat off allocates nothing");
    assert_eq!(events.tick(false), HoldTick::IDLE);
    events.set_repeat(true);
    assert!(events.is_set() && events.repeats());
}

#[test]
fn push_buttons_repeat_while_held() {
    let buttons: Vec<(&str, Make)> = vec![
        (
            "button",
            Box::new(|p| {
                Box::new(
                    Md3Button::new("+", ButtonVariant::Filled)
                        .with_on_click(p.activation())
                        .with_repeat(true),
                )
            }),
        ),
        (
            "fab",
            Box::new(|p| {
                Box::new(
                    Md3Fab::regular(ICON, "Add")
                        .with_on_click(p.activation())
                        .with_repeat(true),
                )
            }),
        ),
        (
            "icon button",
            Box::new(|p| {
                Box::new(
                    Md3IconButton::new(ICON, "Add")
                        .with_on_click(p.activation())
                        .with_repeat(true),
                )
            }),
        ),
    ];
    for (name, make) in buttons {
        keeps_the_repeat_contract(name, &*make);
    }
}

#[test]
fn a_held_key_activates_once_without_repeat() {
    let probe = Probe::new();
    let mut bench = Bench::new(Box::new(
        Md3Button::new("Save", ButtonVariant::Filled).with_on_click(probe.activation()),
    ));
    bench.key(iron_engine_core::core::keyboard::vk::Enter, false);
    bench.key(iron_engine_core::core::keyboard::vk::Enter, true);
    assert_eq!(probe.activations.get(), 1);
}

#[test]
fn a_long_press_on_a_switch_does_not_toggle_it() {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let on = iron_engine_core::core::graph::Signal::new(false);
    let held = Rc::new(Cell::new(0));
    let count = held.clone();
    let mut bench = Bench::new(Box::new(
        Md3Switch::new(on).with_on_long_press(move || count.set(count.get() + 1)),
    ));
    bench.down();
    clock.advance(Duration::from_millis(500));
    bench.step();
    bench.up();
    bench.click();
    bench.settle();
    assert_eq!(held.get(), 1);
    assert!(
        !on.get(),
        "the release of the long press toggled the switch"
    );
    bench.tap();
    bench.settle();
    assert!(on.get(), "a tap toggles");
    on.dispose();
}

#[test]
fn a_finger_may_drift_more_than_a_mouse_before_the_hold_ends() {
    struct Finger;
    impl Drop for Finger {
        fn drop(&mut self) {
            set_pointer_is_touch(false);
        }
    }
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let held = Rc::new(Cell::new(0));
    let count = held.clone();
    let mut bench = Bench::new(Box::new(
        Md3Button::new("Save", ButtonVariant::Filled)
            .with_on_long_press(move || count.set(count.get() + 1)),
    ));
    let drift = HoldTiming::DEFAULT.pointer_slop + 2.0;
    assert!(drift < HoldTiming::DEFAULT.touch_slop);
    // A mouse that far away gave the press up.
    bench.down();
    bench.send(DomEvent::pointer_move(bench.at.0 + drift, bench.at.1));
    clock.advance(Duration::from_millis(600));
    bench.step();
    assert_eq!(held.get(), 0);
    bench.up();
    // A finger did not.
    set_pointer_is_touch(true);
    let _finger = Finger;
    bench.down();
    bench.send(DomEvent::pointer_move(bench.at.0 + drift, bench.at.1));
    clock.advance(Duration::from_millis(600));
    bench.step();
    assert_eq!(held.get(), 1);
}

#[test]
fn disabling_a_held_control_gives_the_long_press_up() {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let disabled = iron_engine_core::core::graph::Signal::new(false);
    let held = Rc::new(Cell::new(0));
    let count = held.clone();
    let mut bench = Bench::new(Box::new(
        Md3Button::new("Save", ButtonVariant::Filled)
            .with_disabled(disabled)
            .with_on_long_press(move || count.set(count.get() + 1)),
    ));
    bench.down();
    disabled.set(true);
    bench.step();
    clock.advance(Duration::from_millis(600));
    bench.settle();
    assert_eq!(held.get(), 0);
    assert!(bench.idle());
    disabled.dispose();
}

#[test]
fn fields_report_hover_and_focus() {
    let fields: Vec<(&str, Make)> = vec![
        (
            "text field",
            Box::new(|p| Box::new(observed_hover_focus!(Md3TextField::new("Name"), p))),
        ),
        (
            "select",
            Box::new(|p| {
                Box::new(observed_hover_focus!(
                    Md3Select::new("Size", ["Small", "Large"]),
                    p
                ))
            }),
        ),
        (
            "number field",
            Box::new(|p| {
                Box::new(observed_hover_focus!(
                    iron_controls::number_field::Md3NumberField::new("Quantity", 1.0),
                    p
                ))
            }),
        ),
        (
            "autocomplete",
            Box::new(|p| {
                Box::new(observed_hover_focus!(
                    iron_controls::autocomplete::Md3Autocomplete::new("City"),
                    p
                ))
            }),
        ),
    ];
    for (name, make) in fields {
        let probe = Probe::new();
        let mut bench = Bench::new(make(&probe));
        bench.hover();
        bench.hover();
        assert_eq!(probe.hover(), [true], "{name}");
        assert!(probe.state().hovered, "{name}");
        bench.kind(DomEventKind::Focus);
        assert_eq!(probe.focus(), [true], "{name}");
        bench.leave();
        assert_eq!(probe.hover(), [true, false], "{name}");
        bench.kind(DomEventKind::Blur);
        assert_eq!(probe.focus(), [true, false], "{name}");
        assert_eq!(probe.state(), InteractionSnapshot::default(), "{name}");
    }
}

#[test]
fn a_field_painted_through_another_widget_reports_what_it_is_told() {
    let probe = Probe::new();
    let mut field = observed_hover_focus!(Md3TextField::new("Name"), &probe);
    field.set_hovered(true);
    field.set_hovered(true);
    field.set_focused(true);
    field.set_focused(false);
    assert_eq!(probe.hover(), [true]);
    assert_eq!(probe.focus(), [true, false]);
}

#[test]
fn signals_bind_to_anything_and_die_with_their_owner() {
    let owner = Owner::new();
    let state = InteractionSignals::new_in(&owner);
    let label = Prop::derived(move || {
        if state.pressed.get() {
            "pressed"
        } else if state.hovered.get() {
            "hovered"
        } else {
            "rest"
        }
        .to_owned()
    });
    let mut bench = Bench::new(Box::new(
        Md3Button::new("Save", ButtonVariant::Filled).with_interaction_signals(&state),
    ));
    assert_eq!(label.get(), "rest");
    bench.hover();
    assert_eq!(label.get(), "hovered");
    bench.down();
    assert_eq!(label.get(), "pressed");
    bench.up();
    bench.leave();
    assert_eq!(label.get(), "rest");
    drop(owner);
    assert!(!state.hovered.is_alive() && !state.pressed.is_alive() && !state.focused.is_alive());
    // The component outlives the signals: nothing is written to dead nodes.
    bench.hover();
    bench.leave();
}

#[test]
fn a_cloned_control_keeps_the_callbacks_and_starts_at_rest() {
    let probe = Probe::new();
    let button = observed!(Md3Button::new("Save", ButtonVariant::Filled), &probe);
    let mut first = Bench::new(Box::new(button.clone()));
    first.hover();
    first.down();
    let mut second = Bench::new(Box::new(button));
    assert!(second.idle() || !second.step(), "the clone holds nothing");
    second.hover();
    assert_eq!(
        probe.hover(),
        [true, true],
        "each copy reports its own hover"
    );
}

#[test]
fn the_hold_timer_counts_on_the_conductor_clock() {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let mut timer = HoldTimer::new();
    assert_eq!(timer.poll(), HoldPoll::Idle);
    timer.arm(Duration::from_millis(500), None);
    assert!(timer.is_pending());
    assert_eq!(timer.poll(), HoldPoll::Waiting { needs_tick: true });
    clock.advance(Duration::from_millis(499));
    assert_eq!(timer.poll(), HoldPoll::Waiting { needs_tick: true });
    clock.advance(Duration::from_millis(1));
    assert_eq!(timer.poll(), HoldPoll::Due);
    assert_eq!(timer.poll(), HoldPoll::Idle);
    timer.arm(Duration::from_millis(500), None);
    timer.cancel();
    assert!(!timer.is_pending());
    assert!(!timer.clone().is_pending());
}

#[test]
fn under_a_host_the_hold_sleeps_on_one_timer_and_wakes_at_the_deadline() {
    use iron_engine_core::core::conductor::{HeadlessHost, TestRuntime};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let rt = TestRuntime::new();
    let mut host = HeadlessHost::new();
    let wakes = Arc::new(AtomicUsize::new(0));
    let woke = || wakes.load(Ordering::SeqCst);

    // Long press.
    let held = Rc::new(Cell::new(0));
    let count = held.clone();
    let mut bench = Bench::new(Box::new(
        Md3Button::new("Save", ButtonVariant::Filled)
            .with_on_long_press(move || count.set(count.get() + 1)),
    ));
    let counter = wakes.clone();
    bench.root.set_wakeup_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    bench.settle();
    assert_eq!(host.time_until_next_timer(), None, "no timer at rest");
    bench.down();
    assert_eq!(
        host.time_until_next_timer(),
        Some(HoldTiming::DEFAULT.long_press)
    );
    bench.settle();
    assert!(!bench.step(), "no polling while the timer waits");
    assert!(!bench.idle(), "visited when the timer wakes the host");
    rt.advance(HoldTiming::DEFAULT.long_press);
    let _ = host.drain();
    assert_eq!(woke(), 1, "one wake-up");
    bench.step();
    assert_eq!(held.get(), 1);
    assert_eq!(host.time_until_next_timer(), None, "nothing scheduled");
    // A release before the deadline drops the timer.
    bench.up();
    bench.down();
    bench.up();
    assert_eq!(host.time_until_next_timer(), None, "released: no timer");
    bench.settle();
    assert!(bench.idle());

    // Repeat: one timer at a time, at the cadence.
    let probe = Probe::new();
    let mut bench = Bench::new(Box::new(
        Md3Button::new("+", ButtonVariant::Filled)
            .with_on_click(probe.activation())
            .with_repeat(true),
    ));
    let counter = wakes.clone();
    bench.root.set_wakeup_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    bench.settle();
    bench.down();
    assert_eq!(
        host.time_until_next_timer(),
        Some(HoldTiming::DEFAULT.repeat_delay)
    );
    // The press animation rests; the virtual clock does not move.
    bench.settle();
    rt.advance(HoldTiming::DEFAULT.repeat_delay);
    let _ = host.drain();
    bench.step();
    assert_eq!(probe.activations.get(), 1);
    for n in 2..=4 {
        assert_eq!(
            host.time_until_next_timer(),
            Some(HoldTiming::DEFAULT.repeat_interval)
        );
        assert!(!bench.step(), "asleep between two repeats");
        rt.advance(HoldTiming::DEFAULT.repeat_interval);
        let _ = host.drain();
        bench.step();
        assert_eq!(probe.activations.get(), n);
    }
    assert_eq!(woke(), 5, "one wake-up per deadline");
    bench.up();
    assert_eq!(host.time_until_next_timer(), None);
}

fn observed_button(probe: &Probe) -> Md3Button {
    observed!(
        Md3Button::new("Save", ButtonVariant::Filled).with_on_click(probe.activation()),
        probe
    )
}

/// A component disabled by the app (not by an event) reports everything
/// `false` at its next tick, to the callbacks and to the signals.
#[test]
fn a_control_disabled_by_the_app_reports_everything_false() {
    let (hovered_focused, rest) = (
        InteractionSnapshot::new(true, false, true),
        InteractionSnapshot::default(),
    );
    // By the setter.
    let probe = Probe::new();
    let mut bench = Bench::new(Box::new(observed_button(&probe)));
    bench.hover();
    bench.kind(DomEventKind::Focus);
    assert_eq!(probe.state(), hovered_focused);
    bench
        .root
        .as_any_mut()
        .downcast_mut::<Md3Button>()
        .unwrap()
        .set_disabled(true);
    bench.settle();
    assert_eq!(probe.state(), rest);
    assert_eq!(probe.hover(), [true, false]);
    assert_eq!(probe.focus(), [true, false]);

    // By a bound signal.
    let probe = Probe::new();
    let disabled = iron_engine_core::core::graph::Signal::new(false);
    let mut bench = Bench::new(Box::new(observed_button(&probe).with_disabled(disabled)));
    bench.hover();
    bench.kind(DomEventKind::Focus);
    assert_eq!(probe.state(), hovered_focused);
    disabled.set(true);
    bench.settle();
    assert_eq!(probe.state(), rest);
    assert_eq!(probe.hover(), [true, false]);
    assert_eq!(probe.focus(), [true, false]);
    disabled.dispose();
}

/// The signals belong to the app and outlive the component: one dropped
/// while hovered, pressed and focused leaves them at rest. A copy that
/// never saw an event writes nothing when it goes.
#[test]
fn a_control_dropped_in_use_leaves_its_signals_at_rest() {
    let probe = Probe::new();
    let button = observed_button(&probe);
    let mut bench = Bench::new(Box::new(button.clone()));
    bench.hover();
    bench.kind(DomEventKind::Focus);
    bench.down();
    let in_use = InteractionSnapshot::new(true, true, true);
    assert_eq!(probe.state(), in_use);
    drop(button.clone());
    drop(button);
    assert_eq!(probe.state(), in_use, "a copy at rest wrote to the signals");
    drop(bench);
    assert_eq!(probe.state(), InteractionSnapshot::default());
}

/// Only the release of the primary button ends a long press: another
/// button pressed and released meanwhile does not bring the click back.
#[test]
fn a_secondary_button_does_not_turn_the_long_press_release_into_a_click() {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let probe = Probe::new();
    let mut bench = Bench::new(Box::new(observed_button(&probe)));
    bench.down();
    clock.advance(Duration::from_millis(500));
    bench.step();
    assert_eq!(probe.long_presses.get(), 1);
    bench.send(DomEvent::pointer_down(bench.at.0, bench.at.1, 2));
    bench.send(DomEvent::pointer_up(bench.at.0, bench.at.1, 2));
    bench.up();
    bench.click();
    bench.settle();
    assert_eq!(probe.activations.get(), 0, "the release clicked");
    bench.tap();
    assert_eq!(probe.activations.get(), 1, "a tap clicks");
}
