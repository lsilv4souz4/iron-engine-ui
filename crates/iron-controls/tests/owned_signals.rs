//! Widgets and animated values made while no owner is current (during a
//! layout, in an event, before any page) give their signals back when they
//! go: nothing they made stays in the graph.

use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::animate::{MotionProps, MotionValue};
use iron_controls::popover::Md3Popover;
use iron_controls::text::Md3Text;
use iron_engine_core::core::graph::live_node_count;

#[test]
fn animated_values_made_with_no_owner_free_their_signals() {
    let before = live_node_count();
    let props: Vec<MotionProps> = (0..20).map(|_| MotionProps::new()).collect();
    let alone = MotionValue::new(0.5_f32);
    let shared = alone.clone();
    assert!(live_node_count() > before, "the values have signals");
    drop(props);
    drop(alone);
    assert!(live_node_count() > before, "a clone keeps its value alive");
    drop(shared);
    assert_eq!(live_node_count(), before);
}

#[test]
fn a_popover_made_with_no_owner_frees_its_controller() {
    let before = live_node_count();
    let popover = Md3Popover::new(
        Md3Button::new("Open", ButtonVariant::Text),
        Md3Text::new("Content"),
    );
    drop(popover);
    assert_eq!(live_node_count(), before);
}

#[test]
fn a_controller_lives_as_long_as_one_of_its_clones() {
    use iron_controls::popover::PopoverController;
    let before = live_node_count();
    let controller = PopoverController::new();
    let kept = controller.clone();
    drop(controller);
    kept.open();
    assert!(kept.is_open(), "a clone still drives the state");
    drop(kept);
    assert_eq!(live_node_count(), before);
}
